//! Opt-in per-thread inclusive wall times. Timings overlap across nested spans.
use std::{cell::RefCell, collections::BTreeMap, time::Instant};
type Totals = BTreeMap<&'static str, (u64, u128)>;
thread_local! {static TOTALS:RefCell<Totals>=RefCell::default();}
pub fn take() -> Totals {
    TOTALS.take()
}
pub(crate) struct Span(pub &'static str, pub Instant);
impl Drop for Span {
    fn drop(&mut self) {
        let ns = self.1.elapsed().as_nanos();
        TOTALS.with_borrow_mut(|all| {
            let entry = all.entry(self.0).or_default();
            entry.0 += 1;
            entry.1 += ns;
        });
    }
}
