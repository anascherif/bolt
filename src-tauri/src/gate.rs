use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub struct TriggerGate(AtomicBool);

pub struct GateToken<'a>(&'a TriggerGate);

impl TriggerGate {
    pub fn try_enter(&self) -> Option<GateToken<'_>> {
        self.0
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| GateToken(self))
    }
}

impl Drop for GateToken<'_> {
    fn drop(&mut self) {
        self.0.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_blocks_second_entry_until_dropped() {
        let g = TriggerGate::default();
        let t = g.try_enter();
        assert!(t.is_some());
        assert!(g.try_enter().is_none());
        drop(t);
        assert!(g.try_enter().is_some());
    }
}
