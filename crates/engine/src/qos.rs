pub fn utility() {
    unsafe {
        let thread = windows_sys::Win32::System::Threading::GetCurrentThread();
        // Background mode lowers CPU, Disk I/O (Very Low), and memory page
        // priority so background catch-up and scanning never lag the UI or
        // evict active applications under memory pressure.
        const THREAD_MODE_BACKGROUND_BEGIN: i32 = 0x0001_0000;
        const ERROR_THREAD_MODE_ALREADY_BACKGROUND: u32 = 402;
        if windows_sys::Win32::System::Threading::SetThreadPriority(
            thread,
            THREAD_MODE_BACKGROUND_BEGIN,
        ) == 0
            && windows_sys::Win32::Foundation::GetLastError()
                != ERROR_THREAD_MODE_ALREADY_BACKGROUND
        {
            windows_sys::Win32::System::Threading::SetThreadPriority(
                thread,
                windows_sys::Win32::System::Threading::THREAD_PRIORITY_BELOW_NORMAL,
            );
        }
    }
}
pub fn user_interactive() {}
pub fn user_initiated() {}
