"""Reads what renderer/src/trace.rs recorded, and finds where the CPU and the GPU wait for each other."""
import bisect
import json
from collections import defaultdict
from pathlib import Path
from statistics import median

# Spans in which a thread does nothing.
WAITS = {"wait for GPU", "wait for work", "wait for display", "wait for tile", "wait for rows", "wait for photo", "wait for screen"}
# Time of a thread outside all spans.
UNKNOWN = "work without a span"
# The recorder's own work, which is left out.
RECORDER = "trace"


class Idle(Exception):
    """Nothing was developed, which is no mistake."""


def quantile(values, share):
    """Between the two nearest values, if it falls between them."""
    values = sorted(values)
    at = share * (len(values) - 1)
    low = int(at)
    return values[low] + (values[min(low + 1, len(values) - 1)] - values[low]) * (at - low)


def bars(values, width=12):
    """A small histogram from the fastest to the slowest."""
    low, high = min(values), max(values)
    counts = [0] * width
    for value in values:
        counts[min(width - 1, int((value - low) / (high - low or 1) * width))] += 1
    # Even a single value shows.
    return "".join(" ▁▂▃▄▅▆▇█"[-(-count * 8 // max(counts))] for count in counts)


def distribution(values, how="auto"):
    """Every value if there are few, quantiles if there are many, or what `how` asks for:
    each, quantiles, histogram, or numbers of percent such as 5,50,95."""
    digits = 0 if median(values) >= 100 else 1 if median(values) >= 20 else 2
    if how == "auto":
        how = "each" if len(values) <= 6 else "range" if len(values) < 20 else "quantiles"
    if how == "each":
        return " ".join(f"{value:.{digits}f}" for value in values)
    if how == "histogram":
        return f"{min(values):.{digits}f} |{bars(values, 40)}| {max(values):.{digits}f}"
    if how == "range":
        points = [0, 50, 100]
    elif how == "quantiles":
        # A quantile needs some values beyond it.
        points = [10, 50, 90, 100] if len(values) < 100 else [1, 10, 50, 90, 99, 100]
    else:
        points = [float(point) for point in how.split(",")]
    names = {0: "min", 100: "max"}
    parts = [f"{names.get(point, f'p{point:g}')} {quantile(values, point / 100):.{digits}f}" for point in points]
    return "  ".join(parts) + (f"  |{bars(values)}|" if len(values) >= 20 else "")


def merge(spans):
    merged = []
    for start, end in sorted(map(tuple, spans)):
        if merged and start <= merged[-1][1]:
            merged[-1][1] = max(merged[-1][1], end)
        else:
            merged.append([start, end])
    return merged


def clip(spans, start, end):
    return [(max(a, start), min(b, end)) for a, b in spans if b > start and a < end]


def total(spans):
    return sum(b - a for a, b in spans)


def subtract(spans, holes):
    """Both sorted and merged."""
    left, holes = [], list(holes)
    for a, b in spans:
        for c, d in clip(holes, a, b):
            if c > a:
                left.append((a, c))
            a = max(a, d)
        if a < b:
            left.append((a, b))
    return left


def innermost(spans):
    """Splits nested spans of one thread into pieces that belong to the innermost one."""
    pieces, stack = [], []

    def close(until):
        while stack and stack[-1][2] <= until:
            name, at, end = stack.pop()
            if end > at:
                pieces.append((at, end, name))
            if stack:
                stack[-1][1] = max(stack[-1][1], end)

    for name, start, end in sorted(spans, key=lambda s: (s[1], -s[2])):
        close(start)
        if stack and start > stack[-1][1]:
            pieces.append((stack[-1][1], start, stack[-1][0]))
        if stack:
            stack[-1][1] = start
        stack.append([name, start, end])
    close(float("inf"))
    return sorted(pieces)


class Recording:
    def __init__(self, path):
        self.cpu = defaultdict(list)  # thread -> (name, start, end, bytes)
        self.gpu = []  # (submission, name, start, end, bytes)
        self.submitted, self.done, marks = {}, {}, []
        self.lost = self.broken = 0
        self.steps = []  # When each began.
        for text in Path(path).read_text().splitlines():
            kind, *rest = json.loads(text)
            if kind == "cpu":
                thread, name, start, end, size = rest
                self.cpu[thread].append((name, start, end, size))
            elif kind == "gpu":
                # One time that was never written would shift the clocks of the whole recording.
                if 0 < rest[2] <= rest[3]:
                    self.gpu.append(tuple(rest))
                else:
                    self.broken += 1
            elif kind == "submit":
                self.submitted[rest[0]] = rest[1]
            elif kind == "done":
                self.done[rest[0]] = rest[1]
            elif kind == "scenario":
                marks.append(rest)
            elif kind == "step":
                self.steps.append(rest[0])
            elif kind == "lost":
                self.lost += 1
        last = max((s[2] for spans in self.cpu.values() for s in spans), default=0)
        first = min((s[1] for spans in self.cpu.values() for s in spans), default=0)
        ends = [at for _, at in marks[1:]] + [last]
        self.scenarios = [(name, at, end) for (name, at), end in zip(marks, ends) if name]
        if not marks:
            self.scenarios = [("recording", first, last)]
        self.align()

    def align(self):
        """Puts GPU times on the CPU's clock.

        A pass starts after its submission, and ends before a wait for it returns. Each one bounds
        the offset between the clocks, and the clocks drift, so this does it for each half second.
        """
        self.uncertainty, self.conflict = 0.0, 0.0
        if not self.gpu:
            return
        first, last = {}, {}
        for number, _, start, end, _ in self.gpu:
            first[number] = min(first.get(number, start), start)
            last[number] = max(last.get(number, end), end)
        windows = defaultdict(lambda: [float("-inf"), float("inf")])
        for number, start in first.items():
            if number not in self.submitted:
                continue
            at = self.submitted[number]
            window = windows[int(at // 5e5)]
            window[0] = max(window[0], at - start)
            if number in self.done:
                window[1] = min(window[1], self.done[number] - last[number])
        good = {key: value for key, value in windows.items() if value[1] < float("inf")}
        if not good:
            raise Idle("The GPU only painted the screen, so nothing waited for it and its clock is unknown")
        self.uncertainty = median((high - low) / 2 for low, high in good.values())
        self.conflict = max(0.0, max(low - high for low, high in good.values()))
        keys = sorted(good)

        def offset(number):
            key = int(self.submitted[number] // 5e5)
            at = min(bisect.bisect_left(keys, key), len(keys) - 1)
            if at and key - keys[at - 1] < abs(keys[at] - key):
                at -= 1
            # The start of work on an idle GPU follows closely, but the wake-up of a thread does not.
            low, high = good[keys[at]]
            return low if low <= high else (low + high) / 2

        self.gpu = [
            (n, name, a + offset(n), b + offset(n), size)
            for n, name, a, b, size in self.gpu
            if n in self.submitted
        ]
        self.gpu.sort(key=lambda p: p[2])

    def timeline(self, path):
        events, threads = [], {"GPU": 0}
        for thread, spans in self.cpu.items():
            number = threads.setdefault(thread, len(threads))
            for name, start, end, size in spans:
                events.append(dict(ph="X", pid=1, tid=number, name=name, ts=start, dur=end - start,
                                   args={"bytes": size} if size else {}))
        for number, name, start, end, size in self.gpu:
            events.append(dict(ph="X", pid=1, tid=0, name=name, ts=start, dur=end - start,
                               args={"submission": number, "bound bytes": size}))
        for name, number in threads.items():
            events.append(dict(ph="M", pid=1, tid=number, name="thread_name", args={"name": name}))
        for name, start, end in self.scenarios:
            events.append(dict(ph="X", pid=2, tid=0, name=name, ts=start, dur=end - start))
        path.write_text(json.dumps({"traceEvents": events}))


def report(recording, say=print, show="auto", step=False):
    results = {}
    say(f"GPU and CPU clocks aligned to about ±{recording.uncertainty:.0f} µs"
          + (f"; WARNING: bounds conflict by {recording.conflict:.0f} µs" if recording.conflict > 20 else ""))
    if recording.lost:
        say("WARNING: some passes were not timed")
    if recording.broken:
        say(f"WARNING: left out {recording.broken} passes with impossible times; see Passes::collect in renderer/src/trace.rs")
    for scenario in recording.scenarios:
        if scenario[0] == "warm-up":
            continue
        results[scenario[0]] = analyse(recording, *scenario, say, show, step)
    return results


def active(recording, threads, window):
    """Leaves out the times when the app had nothing to do."""
    work = [(a, b) for pieces in threads.values() for a, b, n in pieces if n not in WAITS]
    busy = merge([*work, *((a, b) for _, _, a, b, _ in recording.gpu)])
    resting = [(a, b) for a, b in subtract(window, busy) if b - a > 50_000]
    window = subtract(window, resting)
    return window, total(window)


def typical(recording, threads, busy, begins, end, say):
    """What the threads do in the step of middle length, and how much the GPU works meanwhile."""
    steps = sorted(zip(begins, [*begins[1:], end]), key=lambda s: s[1] - s[0])
    start, end = steps[len(steps) // 2]
    rows = []
    # The thread that has most of the step. Others may just have nothing to do.
    lead = max(threads, key=lambda thread: total(clip([p[:2] for p in threads[thread]], start, end)))
    for thread, pieces in threads.items():
        own = [(max(a, start), min(b, end), label) for a, b, label in pieces if b > start and a < end]
        if thread == lead:
            holes = subtract([(start, end)], merge((a, b) for a, b, _ in own))
            own += [(a, b, UNKNOWN) for a, b in holes]
        joined = []
        for a, b, label in sorted(own):
            if joined and joined[-1][2] == label and a - joined[-1][1] < 1:
                joined[-1][1] = b
            else:
                joined.append([a, b, label])
        rows += [(a, b, f"{thread}: {label}") for a, b, label in joined]
    shortest = 0.01 * (end - start)
    say(f"   The step of middle length, {(end - start) / 1000:.2f} ms, without parts under {shortest:.0f} µs:")
    say(f"     {'at':>7} {'takes':>7}  GPU busy")
    for a, b, label in sorted(rows):
        if b - a >= shortest:
            say(f"     {(a - start) / 1000:7.2f} {(b - a) / 1000:7.2f}  {total(clip(busy, a, b)) / (b - a):8.0%}  {label}")


def analyse(recording, name, start, end, say=print, show="auto", step=False, blamed=None):
    threads = {t: innermost([s[:3] for s in spans]) for t, spans in recording.cpu.items()}
    own = merge((a, b) for pieces in threads.values() for a, b, n in pieces if n == RECORDER)
    window = subtract([(start, end)], own)
    wall = total(window)
    if name == "recording":
        window, wall = active(recording, threads, window)
    outside = subtract([(start, end)], window)
    within = lambda spans: subtract(merge(clip(spans, start, end)), outside)
    passes = [p for p in recording.gpu if start <= p[2] < end]
    busy = within([(a, b) for _, _, a, b, _ in passes])
    working = {
        t: within([(a, b) for a, b, n in pieces if n not in WAITS and n != RECORDER])
        for t, pieces in threads.items()
    }
    anyone = merge(span for spans in working.values() for span in spans)
    idle = subtract(window, busy)
    both = total(window) - total(subtract(window, busy)) + total(anyone) - total(merge([*busy, *anyone]))
    waits = [s for spans in recording.cpu.values() for s in spans
             if s[0] == "wait for display" and start <= s[1] < end]
    begins = [at for at in recording.steps if start <= at < end]
    # Without steps, as in the app, times are those of the whole recording.
    count_of_steps = len(begins) or 1
    say(f"\n== {name}: {wall / 1000:.1f} ms"
        + (f", {wall / 1000 / len(begins):.2f} ms a step" if begins else ""))
    say(f"   GPU busy {total(busy) / wall:4.0%}, CPU busy {total(anyone) / wall:4.0%}, "
          f"both at once {both / wall:4.0%}, neither {1 - total(merge([*busy, *anyone])) / wall:4.0%}")

    # Whom the GPU waits for.
    blame = defaultdict(float)
    for thread, pieces in threads.items():
        for a, b, label in pieces:
            if b > start and a < end and label != RECORDER:
                share = total(clip(idle, a, b))
                if share:
                    blame[f"{thread}: {label}"] += share
    known = merge((a, b) for pieces in threads.values() for a, b, _ in pieces)
    blame[f"no thread, or {UNKNOWN}"] = total(subtract(idle, known))
    if blamed is not None:
        blamed.update(blame)
    each_step = " a step" if begins else ""
    say(f"   While the GPU is idle ({total(idle) / 1000 / count_of_steps:.2f} ms{each_step}), threads are in:")
    for label, time in sorted(blame.items(), key=lambda i: -i[1])[:8]:
        if time:
            say(f"     {time / wall:5.1%}  {time / 1000 / count_of_steps:8.2f} ms{each_step}  {label}")
    if step and begins:
        typical(recording, threads, busy, begins, end, say)

    # How long it takes to start the GPU, and to notice that it is done.
    first, last = {}, {}
    for number, _, a, b, _ in passes:
        first[number] = min(first.get(number, a), a)
        last[number] = max(last.get(number, b), b)
    ends = sorted(last.values())
    starts = []
    for number, a in first.items():
        at = recording.submitted[number]
        before = ends[bisect.bisect_left(ends, a) - 1] if bisect.bisect_left(ends, a) else 0
        if before < at:  # The GPU had nothing else to do.
            starts.append(a - at)
    wakes = [recording.done[n] - b for n, b in last.items() if n in recording.done]
    if starts and wakes:
        say(f"   Submit to start on an idle GPU, µs:    {distribution(starts, show)}")
        say(f"   End of GPU work to CPU awake, µs:      {distribution(wakes, show)}")

    if begins:
        say(f"   Start of a step to its picture, ms:    {distribution(delays(recording, start, end), show)}")

    moved = defaultdict(lambda: [0, 0, 0.0])
    for spans in recording.cpu.values():
        for label, a, b, size in spans:
            if start <= a < end and size:
                moved[label][0] += 1
                moved[label][1] += size
                moved[label][2] += b - a
    if moved:
        say("   Data:")
        for label, (count, size, time) in sorted(moved.items(), key=lambda i: -i[1][2]):
            say(f"     {label:20} {count:6} times {size / 1e6:9.1f} MB {time / 1000:8.1f} ms"
                  f" {size / 1e3 / time if time else 0:6.1f} GB/s")

    stages = defaultdict(lambda: [0, 0.0, 0, []])
    for _, label, a, b, size in passes:
        # A chart is much smaller than the photo, so their passes are different work.
        stage = stages[label, size]
        stage[0] += 1
        stage[1] += b - a
        stage[2] += size
        stage[3].append((b - a) / 1000)
    if stages:
        say("   GPU passes (MB: images of one pass, GB/s: if it reads or writes them once):")
        for (label, one), (count, time, size, each) in sorted(stages.items(), key=lambda i: -i[1][1])[:12]:
            say(f"     {label:18} {one / 1e6:5.1f} MB {count:5} times {time / 1000 / count_of_steps:7.2f} ms{each_step} {time / total(busy) if busy else 0:4.0%}"
                  f" {size / 1e3 / time if time and size else 0:7.1f} GB/s   each, ms: {distribution(each, show)}")
    # The best that overlap could do: the slower side alone, with the other one hidden behind it.
    if not waits and busy:
        busiest = max([total(busy), *map(total, working.values())])
        say(f"   With perfect overlap: {busiest / 1000:.1f} ms, {wall / busiest:.2f}× as fast")
    return {"wall_ms": wall / 1000, "gpu_ms": total(busy) / 1000, "paced": bool(waits)}


def delays(recording, start, end):
    """Milliseconds from the start of each step until the GPU has drawn what it submitted."""
    begins = [at for at in recording.steps if start <= at < end]
    last = {}
    for number, _, _, b, _ in recording.gpu:
        at = bisect.bisect_right(begins, recording.submitted[number]) - 1
        if at >= 0 and recording.submitted[number] < end:
            last[at] = max(last.get(at, b), b)
    return [(b - begins[at]) / 1000 for at, b in last.items()]


def summary(recording, name):
    """How long a step of a scenario takes, what of it the GPU works, and what it waits for most."""
    for label, start, end in recording.scenarios:
        if label != name:
            continue
        found = {}
        begins = [at for at in recording.steps if start <= at < end]
        result = analyse(recording, label, start, end, lambda *_: None, blamed=found)
        count = len(begins) or 1
        return {"step": result["wall_ms"] / count, "gpu": result["gpu_ms"] / count,
                "busy": result["gpu_ms"] / result["wall_ms"], "delays": delays(recording, start, end),
                "blame": max(found, key=found.get) if found else ""}
    raise KeyError(name)


def costs(recording, name, steps):
    """Milliseconds of each step that the GPU spends in each pass, and each thread in its work."""
    found = defaultdict(float)
    for label, start, end in recording.scenarios:
        if label != name:
            continue
        for _, what, a, b, _ in recording.gpu:
            if start <= a < end:
                found[f"GPU {what}"] += b - a
        for thread, spans in recording.cpu.items():
            for a, b, what in innermost([s[:3] for s in spans]):
                if start <= a < end and what not in WAITS and what != RECORDER:
                    found[f"{thread} thread: {what}"] += b - a
    return {what: time / 1000 / steps for what, time in found.items()}


def passes(recording, name):
    """Times and bytes of each pass in a scenario."""
    found = defaultdict(list)
    for label, start, end in recording.scenarios:
        for _, what, a, b, size in recording.gpu:
            if label == name and start <= a < end:
                found[what].append(((b - a) / 1000, size))
    return found
