# /// script
# requires-python = ">=3.14"
# dependencies = []
# ///
"""Record resolved Android and Rust dependency licenses and notice texts."""
from pathlib import Path
import json
import subprocess

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "local/dependency-notices.txt"
# The libraries that scripts/android adds, with the licenses from their Maven POMs.
ANDROID = [
    ("com.microsoft.onnxruntime:onnxruntime-android:1.29.0", "MIT License (https://opensource.org/licenses/MIT)"),
    ("com.qualcomm.qti:onnxruntime-android-qnn:2.8.0", "MIT License (https://opensource.org/licenses/MIT)"),
    ("com.qualcomm.qti:qnn-runtime:2.52.0", "Qualcomm AI Hub Model License (https://softwarecenter.qualcomm.com/api/download/software/licenses/ai_model_hub/v1/LICENSE.pdf)"),
]

rust = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", "aarch64-linux-android"],
    cwd=ROOT, text=True,
))
packages = {package["id"]: package for package in rust["packages"]}
nodes = {node["id"]: node["deps"] for node in rust["resolve"]["nodes"]}
seen = set()
pending = [next(package["id"] for package in rust["packages"] if package["name"] == "grainlegit-app")]
while pending:
    node = pending.pop()
    if node in seen:
        continue
    seen.add(node)
    pending.extend(dep["pkg"] for dep in nodes[node] if any(
        kind["kind"] != "dev" for kind in dep["dep_kinds"]
    ))

lines = ["Android libraries", ""]
lines += [f"{coords}  {license}" for coords, license in ANDROID]

lines += ["", "Rust Android dependencies and build dependencies", ""]
appendix = []
for pkg in sorted((packages[node] for node in seen), key=lambda item: item["name"]):
    label = f"{pkg['name']} {pkg['version']}"
    lines.append(f"{label}  {pkg.get('license') or pkg.get('license_file') or 'See upstream'}")
    directory = Path(pkg["manifest_path"]).parent
    if directory.is_relative_to(ROOT):
        continue
    notices = sorted({path for pattern in ("LICENSE*", "COPYING*", "NOTICE*")
                      for path in directory.glob(pattern) if path.is_file()})
    for path in notices:
        appendix += ["", f"{label}  {path.name}", path.read_text(errors="replace")]

OUTPUT.parent.mkdir(parents=True, exist_ok=True)
OUTPUT.write_text("\n".join(lines + appendix) + "\n")
print(OUTPUT)
