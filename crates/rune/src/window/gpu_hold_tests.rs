use super::{GpuHold, Holds};
use crate::render::cpu_boot::NeedsGpu;
use crate::window::CpuFirst;

#[test]
fn holds_nest_end_on_drop_and_are_remembered() {
    static LOCAL: Holds = Holds::new();
    let degraded = |failed| CpuFirst::linux_degraded_without_gpu(failed, LOCAL.ever_held(), NeedsGpu::Effect);
    assert!(!LOCAL.held() && !LOCAL.ever_held());
    assert!(!degraded(false), "never held");
    assert!(degraded(true), "the GPU failed");

    let first = LOCAL.hold();
    let second = LOCAL.hold();
    assert!(LOCAL.held() && degraded(false), "held");
    drop(first);
    assert!(LOCAL.held(), "one hold is left");
    drop(second);
    assert!(!LOCAL.held());
    assert!(LOCAL.ever_held() && degraded(false), "released");
}

#[test]
fn a_hold_can_be_dropped_on_any_thread() {
    fn send_and_sync<T: Send + Sync>() {}
    send_and_sync::<GpuHold>();
}
