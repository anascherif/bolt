pub struct SessionSlot<T> {
    current: Option<(u64, T)>,
    next_id: u64,
    keeping: bool,
}

impl<T> Default for SessionSlot<T> {
    fn default() -> Self {
        Self { current: None, next_id: 1, keeping: false }
    }
}

// Each session gets an id so a request that finishes after its popup was closed
// cannot write into the next session, and a double Keep cannot paste twice.
impl<T> SessionSlot<T> {
    pub fn start(&mut self, payload: T) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.current = Some((id, payload));
        self.keeping = false;
        id
    }

    pub fn is_current(&self, id: u64) -> bool {
        self.current.as_ref().is_some_and(|(cur, _)| *cur == id)
    }

    pub fn current(&self) -> Option<(u64, &T)> {
        self.current.as_ref().map(|(id, p)| (*id, p))
    }

    pub fn current_mut(&mut self, id: u64) -> Option<&mut T> {
        self.current.as_mut().filter(|(i, _)| *i == id).map(|(_, t)| t)
    }

    pub fn end(&mut self) {
        self.current = None;
        self.keeping = false;
    }

    pub fn begin_keep(&mut self) -> Option<&T> {
        if self.keeping {
            return None;
        }
        let (_, payload) = self.current.as_ref()?;
        self.keeping = true;
        Some(payload)
    }

    // A Keep from a popup that has since moved on to another session must not paste into it.
    pub fn begin_keep_for(&mut self, id: u64) -> Option<&T> {
        if !self.is_current(id) {
            return None;
        }
        self.begin_keep()
    }

    pub fn keep_failed(&mut self) {
        self.keeping = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_of_an_ended_session_is_stale() {
        let mut slot = SessionSlot::default();
        let first = slot.start("a");
        slot.end();
        let second = slot.start("b");
        assert!(!slot.is_current(first));
        assert!(slot.is_current(second));
    }

    #[test]
    fn nothing_is_current_after_end() {
        let mut slot = SessionSlot::default();
        let id = slot.start("a");
        slot.end();
        assert!(!slot.is_current(id));
        assert!(slot.current().is_none());
    }

    #[test]
    fn current_returns_payload_and_id() {
        let mut slot = SessionSlot::default();
        let id = slot.start("a");
        assert_eq!(slot.current(), Some((id, &"a")));
    }

    #[test]
    fn second_keep_is_refused() {
        let mut slot = SessionSlot::default();
        slot.start("a");
        assert_eq!(slot.begin_keep(), Some(&"a"));
        assert_eq!(slot.begin_keep(), None);
    }

    #[test]
    fn failed_keep_can_be_retried() {
        let mut slot = SessionSlot::default();
        slot.start("a");
        slot.begin_keep();
        slot.keep_failed();
        assert_eq!(slot.begin_keep(), Some(&"a"));
    }

    #[test]
    fn keep_for_an_old_session_is_refused() {
        let mut slot = SessionSlot::default();
        let old = slot.start("a");
        slot.end();
        let new = slot.start("b");
        assert_eq!(slot.begin_keep_for(old), None);
        assert_eq!(slot.begin_keep_for(new), Some(&"b"));
    }

    #[test]
    fn new_session_clears_keeping() {
        let mut slot = SessionSlot::default();
        slot.start("a");
        slot.begin_keep();
        slot.end();
        slot.start("b");
        assert_eq!(slot.begin_keep(), Some(&"b"));
    }

    #[test]
    fn current_mut_changes_only_the_named_session() {
        let mut slot = SessionSlot::default();
        let old = slot.start(1);
        let id = slot.start(2);
        assert!(slot.current_mut(old).is_none());
        *slot.current_mut(id).unwrap() = 3;
        assert_eq!(slot.current(), Some((id, &3)));
    }
}
