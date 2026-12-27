//! Lifecycle of the optional, app-owned OpenSeeFace helper.

#[cfg(target_os = "linux")]
use std::{
    ffi::OsStr,
    io,
    process::{Child, Command, ExitStatus, Stdio},
};

#[cfg(target_os = "linux")]
#[derive(Default)]
pub(crate) struct TrackerProcess {
    child: Option<Child>,
}

#[cfg(target_os = "linux")]
impl TrackerProcess {
    // The face action is temporarily hidden. Keep the launcher covered by
    // lifecycle tests without enabling a helper in normal desktop sessions.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn start(&mut self, program: &OsStr) -> io::Result<()> {
        self.spawn(Command::new(program))
    }

    fn spawn(&mut self, mut command: Command) -> io::Result<()> {
        if self.child.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "tracker already started",
            ));
        }
        // The pet's stdin can carry control messages. Only the pet may read it.
        self.child = Some(command.stdin(Stdio::null()).spawn()?);
        Ok(())
    }

    pub(crate) fn poll_exit(&mut self) -> io::Result<Option<ExitStatus>> {
        let Some(child) = self.child.as_mut() else {
            return Ok(None);
        };
        let status = child.try_wait()?;
        if status.is_some() {
            self.child = None;
        }
        Ok(status)
    }

    pub(crate) fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for TrackerProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn tracker_receives_eof_and_reports_its_exit_once() {
        let mut tracker = TrackerProcess::default();
        let mut command = Command::new("/bin/sh");
        // A pipe would block; inherited input could supply a pet control message.
        command.args([
            "-c",
            "test /proc/self/fd/0 -ef /dev/null || exit 91; read -r line && exit 92; exit 23",
        ]);
        tracker.spawn(command).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let status = loop {
            if let Some(status) = tracker.poll_exit().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "tracker was not reaped");
            std::thread::sleep(Duration::from_millis(2));
        };
        assert_eq!(status.code(), Some(23));
        assert!(tracker.poll_exit().unwrap().is_none());
    }

    #[test]
    fn failed_start_and_stop_leave_tracker_restartable() {
        let mut tracker = TrackerProcess::default();
        assert!(tracker.start(OsStr::new("")).is_err());
        assert!(tracker.poll_exit().unwrap().is_none());
        for _ in 0..2 {
            tracker.start(OsStr::new("/bin/true")).unwrap();
            assert_eq!(
                tracker.start(OsStr::new("/bin/true")).unwrap_err().kind(),
                io::ErrorKind::AlreadyExists
            );
            tracker.stop();
            assert!(tracker.poll_exit().unwrap().is_none());
        }
    }
}
