//! Held only by the encoding thread. An unavailable inhibitor must not prevent capture.

#[cfg(target_os = "linux")]
pub fn hold() -> Option<zbus::OwnedFd> {
    // login1 drops the block as soon as the descriptor closes, including on a crash.
    let request = async {
        let bus = zbus::Connection::system().await?;
        let reply = bus
            .call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                Some("org.freedesktop.login1.Manager"),
                "Inhibit",
                &("idle:sleep", "Marginalia", "正在錄製課程", "block"),
            )
            .await?;
        reply.body().deserialize::<zbus::OwnedFd>()
    };
    tokio::runtime::Handle::current()
        .block_on(async { tokio::time::timeout(std::time::Duration::from_secs(2), request).await.ok()?.ok() })
}

#[cfg(target_os = "macos")]
pub struct Assertion(std::process::Child);

#[cfg(target_os = "macos")]
pub fn hold() -> Option<Assertion> {
    std::process::Command::new("/usr/bin/caffeinate")
        .args(["-i", "-w", &std::process::id().to_string()])
        .stdin(std::process::Stdio::null())
        .spawn()
        .ok()
        .map(Assertion)
}

#[cfg(target_os = "macos")]
impl Drop for Assertion {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(windows)]
use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};

#[cfg(windows)]
pub struct Assertion(u32);

#[cfg(windows)]
pub fn hold() -> Option<Assertion> {
    // SAFETY: only documented flags. Both calls are on the same blocking worker thread.
    let previous = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
    (previous != 0).then_some(Assertion(previous))
}

#[cfg(windows)]
impl Drop for Assertion {
    fn drop(&mut self) {
        // SAFETY: restore the state returned for this thread.
        unsafe {
            SetThreadExecutionState(self.0 | ES_CONTINUOUS);
        }
    }
}
