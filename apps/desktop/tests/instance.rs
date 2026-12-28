//! Keep this test in its own process. On Unix, a backend spawned by a concurrent test can hold
//! a copy of the lock between fork and exec, even after we drop ours.

#[path = "../src/instance.rs"]
mod instance;

#[test]
fn the_second_app_is_refused_until_the_first_ends() {
    let dir = tempfile::tempdir().unwrap();
    let first = instance::claim(dir.path()).unwrap();
    assert!(instance::claim(dir.path()).is_err());
    drop(first);
    let _next = instance::claim(dir.path()).unwrap();
}
