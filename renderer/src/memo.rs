//! The one rule for keeping results: a result is good for as long as its key stays the same.
//!
//! The key of a stage has its own settings, and the version of what it reads from the stage
//! before. So a stage that runs again makes everything after it run again, and no stage has to
//! know which others depend on it.

/// The last result of a stage, with what it was made from.
pub struct Memo<K, V> {
    made: Option<(K, V)>,
    version: u64,
}

impl<K, V> Default for Memo<K, V> {
    fn default() -> Self {
        Self {
            made: None,
            version: 0,
        }
    }
}

impl<K: PartialEq, V> Memo<K, V> {
    /// The result for this key. Drops any other, so that its memory is free for the next.
    pub fn find(&mut self, key: &K) -> Option<&V> {
        if self.made.as_ref().is_some_and(|(made, _)| made != key) {
            self.forget();
        }
        self.value()
    }

    pub fn keep(&mut self, key: K, value: V) {
        self.version += 1;
        self.made = Some((key, value));
    }

    pub fn forget(&mut self) {
        if self.made.take().is_some() {
            self.version += 1;
        }
    }

    pub fn key(&self) -> Option<&K> {
        self.made.as_ref().map(|(key, _)| key)
    }

    pub fn value(&self) -> Option<&V> {
        self.made.as_ref().map(|(_, value)| value)
    }

    pub fn value_mut(&mut self) -> Option<&mut V> {
        self.made.as_mut().map(|(_, value)| value)
    }

    /// Differs for every result, and without one, for the keys of the stages that read it.
    pub fn version(&self) -> u64 {
        self.version
    }
}

#[cfg(test)]
mod tests {
    use super::Memo;

    #[test]
    fn a_stage_runs_again_when_the_one_before_it_did() {
        let mut first = Memo::default();
        first.keep("light", 1);
        let mut second = Memo::default();
        second.keep((first.version(), "grain"), 2);
        assert_eq!(second.find(&(first.version(), "grain")), Some(&2));
        // The same settings, but made anew.
        first.keep("light", 1);
        assert_eq!(second.find(&(first.version(), "grain")), None);
        assert_eq!(second.key(), None);
    }
}
