use mf_core::background::{lower_this_thread, this_thread_is_lowered};

#[test]
fn lowered_thread_reports_low_priority() {
    let other = std::thread::spawn(|| this_thread_is_lowered()).join().unwrap();
    let (worked, now) = std::thread::spawn(|| (lower_this_thread(), this_thread_is_lowered())).join().unwrap();
    assert!(!other, "a new thread starts at normal priority");
    assert!(worked && now);
    assert!(!this_thread_is_lowered(), "only the calling thread changes");
}
