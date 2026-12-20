//! Background work (scanning, AI, loading) must never take processor time from the screen.
//! On a slow PC the system then runs it only when the screen does not need the processor.

/// Gives the calling thread the lowest priority. Returns false if the system refused.
pub fn lower_this_thread() -> bool {
    imp::lower()
}

/// Whether the calling thread has the lowest priority.
pub fn this_thread_is_lowered() -> bool {
    imp::is_lowered()
}

#[cfg(target_os = "linux")]
mod imp {
    // On Linux, the nice value of a thread id applies to that thread only.
    pub fn lower() -> bool {
        unsafe { libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 19) == 0 }
    }
    pub fn is_lowered() -> bool {
        unsafe {
            *libc::__errno_location() = 0;
            libc::getpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t) == 19
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use libc::qos_class_t::QOS_CLASS_BACKGROUND;
    pub fn lower() -> bool {
        unsafe { libc::pthread_set_qos_class_self_np(QOS_CLASS_BACKGROUND, 0) == 0 }
    }
    pub fn is_lowered() -> bool {
        let mut class = libc::qos_class_t::QOS_CLASS_UNSPECIFIED;
        let mut relative = 0;
        let read = unsafe { libc::pthread_get_qos_class_np(libc::pthread_self(), &mut class, &mut relative) };
        read == 0 && matches!(class, QOS_CLASS_BACKGROUND)
    }
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_IDLE,
    };
    pub fn lower() -> bool {
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_IDLE) != 0 }
    }
    pub fn is_lowered() -> bool {
        unsafe { GetThreadPriority(GetCurrentThread()) == THREAD_PRIORITY_IDLE }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod imp {
    pub fn lower() -> bool {
        false
    }
    pub fn is_lowered() -> bool {
        false
    }
}
