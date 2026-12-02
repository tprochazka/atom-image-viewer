use std::{mem::size_of, ptr};

use mach2::{
    host_info::HOST_VM_INFO64_REV2_COUNT, kern_return::KERN_SUCCESS, mach_host::host_statistics64,
    mach_init::mach_host_self, mach_port::mach_port_deallocate, port::MACH_PORT_NULL,
    traps::mach_task_self, vm_statistics::vm_statistics64,
};

pub(super) fn physical_memory() -> Option<(u64, u64)> {
    let mut total = 0u64;
    let mut size = size_of::<u64>();
    let mut stats = vm_statistics64::default();
    let mut count = HOST_VM_INFO64_REV2_COUNT;
    // Both calls write into initialized, correctly sized buffers. Each
    // mach_host_self call gives us a send right, which is released below.
    unsafe {
        if libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            ptr::from_mut(&mut total).cast(),
            &mut size,
            ptr::null_mut(),
            0,
        ) != 0
            || size != size_of::<u64>()
        {
            return None;
        }
        let host = mach_host_self();
        if host == MACH_PORT_NULL {
            return None;
        }
        let result = host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            ptr::from_mut(&mut stats).cast(),
            &mut count,
        );
        let _ = mach_port_deallocate(mach_task_self(), host);
        if result != KERN_SUCCESS || count < HOST_VM_INFO64_REV2_COUNT {
            return None;
        }
        let page_size = u64::try_from(libc::sysconf(libc::_SC_PAGESIZE))
            .ok()
            .filter(|&n| n > 0)?;
        // Free already includes speculative pages. File-backed pages are
        // reclaimable; don't count compressed or arbitrary anonymous pages.
        let available = (u64::from(stats.free_count) + u64::from(stats.external_page_count))
            .checked_mul(page_size)?
            .min(total);
        Some((total, available))
    }
}
