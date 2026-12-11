use crate::clock::host::{Host, LocalTime};

#[derive(Copy, Clone, Debug, Default)]
pub struct SystemHost;

impl Host for SystemHost {
    fn now(&self) -> f64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("the host clock predates the Unix epoch")
            .as_secs_f64()
    }

    fn local(&self, unix_secs: i64) -> LocalTime {
        let seconds = unix_secs as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let result = unsafe { libc::localtime_r(&seconds, &mut tm) };
        assert!(!result.is_null(), "localtime_r failed for {unix_secs}");
        LocalTime {
            year: tm.tm_year + 1900,
            month: (tm.tm_mon + 1) as u8,
            day: tm.tm_mday as u8,
            weekday: tm.tm_wday as u8,
            hour: tm.tm_hour as u8,
            minute: tm.tm_min as u8,
            second: tm.tm_sec as u8,
        }
    }
}
