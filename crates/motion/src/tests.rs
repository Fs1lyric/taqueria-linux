use super::*;

const DT: f32 = 1.0 / 120.0;

// The reduced-motion flag is global; serialize tests that depend on it.
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn run(a: &mut Animated<f32>, seconds: f32) -> (f32, f32) {
    // Returns (max value seen, time to settle).
    let mut max = f32::MIN;
    let mut t = 0.0;
    while a.step(DT) {
        max = max.max(a.value());
        t += DT;
        if t > seconds {
            break;
        }
    }
    (max.max(a.value()), t)
}

#[test]
fn settles_exactly_on_target() {
    let _g = lock();
    for spring in [Spring::PRESS, Spring::SNAPPY, Spring::SMOOTH, Spring::MORPH, Spring::BOUNCY, Spring::FOLLOW, Spring::JELLY] {
        let mut a = Animated::new(0.0, spring);
        a.animate_to(1.0);
        let (_, t) = run(&mut a, 10.0);
        assert!(a.is_settled(), "{spring:?} did not settle");
        assert_eq!(a.value(), 1.0, "{spring:?} must land exactly on target");
        assert!(t < 4.0 * spring.response / spring.damping.max(0.2), "{spring:?} took {t}s");
    }
}

#[test]
fn no_overshoot_at_critical_damping() {
    let _g = lock();
    let mut a = Animated::new(0.0, Spring::new(0.3, 1.0));
    a.animate_to(100.0);
    let (max, _) = run(&mut a, 5.0);
    assert!(max <= 100.0 + 1e-3, "overshoot: {max}");
}

#[test]
fn underdamped_overshoot_matches_theory() {
    let _g = lock();
    // Peak overshoot of a unit step is exp(-ζπ/√(1-ζ²)).
    let z: f32 = 0.55;
    let mut a = Animated::new(0.0, Spring::new(0.35, z));
    a.animate_to(1.0);
    let (max, _) = run(&mut a, 5.0);
    let expected = 1.0 + (-z * std::f32::consts::PI / (1.0 - z * z).sqrt()).exp();
    assert!((max - expected).abs() < 0.01, "max {max} expected {expected}");
}

#[test]
fn interruption_preserves_position_and_velocity() {
    let _g = lock();
    let mut a = Animated::new(0.0, Spring::SMOOTH);
    a.animate_to(100.0);
    for _ in 0..12 {
        a.step(DT);
    }
    let (pos, vel) = (a.value(), a.velocity()[0]);
    assert!(vel > 0.0);
    a.animate_to(-50.0);
    assert_eq!(a.value(), pos, "retarget must not jump");
    assert_eq!(a.velocity()[0], vel, "retarget must keep velocity");
    // The next step continues forward briefly (momentum) instead of reversing instantly.
    a.step(DT);
    assert!(a.value() > pos, "momentum lost on retarget");
}

#[test]
fn hue_takes_short_path() {
    let _g = lock();
    let mut c = Animated::new(Hsla { h: 0.95, s: 1., l: 0.5, a: 1. }, Spring::SNAPPY);
    c.animate_to(Hsla { h: 0.05, s: 1., l: 0.5, a: 1. });
    c.step(0.05);
    let h = c.value().h;
    assert!(h > 0.9 || h < 0.1, "went the long way: {h}");
}

#[test]
fn bounds_animate_all_lanes() {
    let _g = lock();
    let from = Bounds::new(point(px(0.), px(0.)), size(px(10.), px(10.)));
    let to = Bounds::new(point(px(100.), px(50.)), size(px(200.), px(300.)));
    let mut b = Animated::new(from, Spring::SMOOTH);
    b.animate_to(to);
    while b.step(DT) {}
    assert_eq!(b.value(), to);
}

#[test]
fn reduced_motion_snaps_transforms_and_fades_opacity() {
    let _g = lock();
    // Note: global flag; this is the only test that sets it.
    set_reduced_motion(true);
    let mut pos = Animated::new(0.0, Spring::SMOOTH);
    pos.animate_to(10.0);
    assert!(pos.is_settled() && pos.value() == 10.0);

    let mut op = Animated::fade(0.0, Spring::SMOOTH);
    op.animate_to(1.0);
    op.step(0.06);
    assert!((op.value() - 0.5).abs() < 0.01, "halfway at 60ms: {}", op.value());
    op.step(0.07);
    assert!(op.is_settled() && op.value() == 1.0);
    set_reduced_motion(false);
}
