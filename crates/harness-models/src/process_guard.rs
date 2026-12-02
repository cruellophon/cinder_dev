//! Cross-platform process-lifetime guard and orphaned local-engine reaper.
//!
//! On Windows, binds managed `llama-server.exe` children to a Job Object with
//! `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` so OS termination/crashes immediately free VRAM,
//! and reaps any orphaned Cinder-managed `llama-server.exe` whose parent PID is dead.

use std::path::Path;

#[cfg(windows)]
mod imp {
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::path::Path;
    use std::ptr;

    const JOB_OBJECT_EXTENDED_LIMIT_INFO: i32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    const PROCESS_ALL_ACCESS: u32 = 0x001F_0FFF;
    const PROCESS_TERMINATE: u32 = 0x0001;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: isize = -1;

    #[repr(C)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(lp_job_attributes: *const c_void, lp_name: *const u16) -> isize;
        fn SetInformationJobObject(
            h_job: isize,
            job_object_info_class: i32,
            lp_job_object_info: *const c_void,
            cb_job_object_info_length: u32,
        ) -> i32;
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> isize;
        fn AssignProcessToJobObject(h_job: isize, h_process: isize) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> isize;
        fn Process32FirstW(h_snapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn QueryFullProcessImageNameW(
            h_process: isize,
            dw_flags: u32,
            lp_exe_name: *mut u16,
            lpdw_size: *mut u32,
        ) -> i32;
        fn TerminateProcess(h_process: isize, u_exit_code: u32) -> i32;
    }

    pub struct ProcessGuard(isize);
    unsafe impl Send for ProcessGuard {}
    unsafe impl Sync for ProcessGuard {}

    impl ProcessGuard {
        pub fn attach_pid(pid: u32) -> Option<Self> {
            unsafe {
                let job = CreateJobObjectW(ptr::null(), ptr::null());
                if job == 0 {
                    return None;
                }
                let mut info: JobObjectExtendedLimitInformation = zeroed();
                info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    job,
                    JOB_OBJECT_EXTENDED_LIMIT_INFO,
                    (&info as *const JobObjectExtendedLimitInformation) as *const c_void,
                    size_of::<JobObjectExtendedLimitInformation>() as u32,
                ) == 0
                {
                    CloseHandle(job);
                    return None;
                }
                let proc_h = OpenProcess(PROCESS_ALL_ACCESS, 0, pid);
                if proc_h == 0 {
                    CloseHandle(job);
                    return None;
                }
                let ok = AssignProcessToJobObject(job, proc_h);
                CloseHandle(proc_h);
                if ok == 0 {
                    CloseHandle(job);
                    return None;
                }
                Some(Self(job))
            }
        }
    }

    impl Drop for ProcessGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    CloseHandle(self.0);
                }
                self.0 = 0;
            }
        }
    }

    pub fn reap_orphaned_llama_servers(managed_bin: &Path) -> usize {
        let target_norm = managed_bin
            .to_string_lossy()
            .replace('/', "\\")
            .to_ascii_lowercase();
        let my_pid = std::process::id();
        let mut live_pids: HashSet<u32> = HashSet::new();
        let mut candidates: Vec<(u32, u32)> = Vec::new();

        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == 0 || snap == INVALID_HANDLE_VALUE {
                return 0;
            }
            let mut entry: ProcessEntry32W = zeroed();
            entry.dw_size = size_of::<ProcessEntry32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    live_pids.insert(entry.th32_process_id);
                    let nul = entry
                        .sz_exe_file
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.sz_exe_file.len());
                    let exe = String::from_utf16_lossy(&entry.sz_exe_file[..nul]);
                    if exe.eq_ignore_ascii_case("llama-server.exe") {
                        candidates.push((entry.th32_process_id, entry.th32_parent_process_id));
                    }
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);

            let mut reaped = 0usize;
            for (pid, ppid) in candidates {
                if ppid == my_pid || live_pids.contains(&ppid) {
                    continue;
                }
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, 0, pid);
                if h == 0 {
                    continue;
                }
                let mut buf = [0u16; 1024];
                let mut len = buf.len() as u32;
                let matches_managed =
                    if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 {
                        let img = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
                        img == target_norm
                            || img.ends_with("\\cinder\\engines\\llama-cpp\\llama-server.exe")
                    } else {
                        false
                    };
                if matches_managed && TerminateProcess(h, 1) != 0 {
                    reaped += 1;
                    tracing::warn!(
                        pid,
                        dead_parent_pid = ppid,
                        "Reaped orphaned Cinder llama-server.exe to free VRAM"
                    );
                }
                CloseHandle(h);
            }
            reaped
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    pub struct ProcessGuard;

    impl ProcessGuard {
        pub fn attach_pid(_pid: u32) -> Option<Self> {
            None
        }
    }

    pub fn reap_orphaned_llama_servers(_managed_bin: &Path) -> usize {
        0
    }
}

pub use imp::ProcessGuard;

pub fn reap_orphaned_llama_servers(managed_bin: &Path) -> usize {
    imp::reap_orphaned_llama_servers(managed_bin)
}
