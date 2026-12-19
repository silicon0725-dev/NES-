//! waveOut 仅在 Windows 上可用；其他平台仍支持离线混音。
use std::fmt;

/// 设备层可报告的失败点。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioError {
    /// 系统没有任何 waveOut 输出设备（`waveOutGetNumDevs() == 0`）。
    NoDevice,
    /// 打开失败：`code` 是 winmm `MMRESULT`（32 = WAVERR_BADFORMAT，
    /// 6 = MMSYSERR_NODRIVER，4 = MMSYSERR_ALLOCATED；0 表示在 FFI 之前
    /// 就被参数检查拒绝）。
    OpenFailed { code: u32 },
    /// 进程内已有一个 `AudioDevice` 未关闭（本 crate 同一时刻只允许一个）。
    AlreadyOpen,
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AudioError::NoDevice => {
                write!(
                    f,
                    "音频设备：没有可用的 waveOut 输出设备（waveOutGetNumDevs 返回 0）"
                )
            }
            AudioError::OpenFailed { code } => {
                write!(f, "音频设备：waveOutOpen 失败（MMRESULT = {code}）")
            }
            AudioError::AlreadyOpen => {
                write!(
                    f,
                    "音频设备：进程内已有一个 AudioDevice 未关闭（同一时刻只允许一个）"
                )
            }
        }
    }
}

impl std::error::Error for AudioError {}

#[cfg(windows)]
#[path = "device.rs"]
mod backend;

#[cfg(not(windows))]
mod backend {
    use super::AudioError;
    use crate::Mixer;
    use std::sync::{Arc, Mutex};

    pub fn waveout_device_count() -> u32 {
        0
    }
    pub fn underruns() -> u64 {
        0
    }

    #[derive(Debug)]
    pub struct AudioDevice {
        _private: (),
    }

    impl AudioDevice {
        pub fn open(
            _mixer: Arc<Mutex<Mixer>>,
            device_rate: u32,
            channels: u16,
        ) -> Result<Self, AudioError> {
            if device_rate == 0 || !matches!(channels, 1 | 2) {
                return Err(AudioError::OpenFailed { code: 0 });
            }
            Err(AudioError::NoDevice)
        }
        pub fn is_open(&self) -> bool {
            unreachable!("a non-Windows audio device cannot be opened")
        }
        pub fn device_rate(&self) -> u32 {
            unreachable!("a non-Windows audio device cannot be opened")
        }
        pub fn channels(&self) -> u16 {
            unreachable!("a non-Windows audio device cannot be opened")
        }
        pub fn close(self) {
            unreachable!("a non-Windows audio device cannot be opened")
        }
    }
}

pub use backend::{underruns, waveout_device_count, AudioDevice};
