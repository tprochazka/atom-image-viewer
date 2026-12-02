use std::{
    io,
    mem::{offset_of, size_of},
    ptr,
};

use mach2::{
    host_info::HOST_VM_INFO64_COUNT, kern_return::KERN_SUCCESS, mach_host::host_statistics64,
    mach_init::mach_host_self, mach_port::mach_port_deallocate, port::MACH_PORT_NULL,
    traps::mach_task_self, vm_statistics::vm_statistics64,
};

pub(super) fn physical_memory() -> io::Result<(u64, u64)> {
    let mut total = 0u64;
    let mut size = size_of::<u64>();
    let mut stats = vm_statistics64::default();
    let mut count = HOST_VM_INFO64_COUNT;
    let required_bytes = offset_of!(vm_statistics64, external_page_count) + size_of::<u32>();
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
        {
            return Err(io::Error::last_os_error());
        }
        if size != size_of::<u64>() {
            return Err(io::Error::other(format!(
                "unexpected hw.memsize length {size}"
            )));
        }
        let host = mach_host_self();
        if host == MACH_PORT_NULL {
            return Err(io::Error::other("no Mach host port"));
        }
        let result = host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            ptr::from_mut(&mut stats).cast(),
            &mut count,
        );
        let _ = mach_port_deallocate(mach_task_self(), host);
        // Older kernels return only the prefix they implement. This policy
        // needs counters through external_page_count, regardless of revision.
        if result != KERN_SUCCESS || count as usize * size_of::<i32>() < required_bytes {
            return Err(io::Error::other(format!(
                "host_statistics64 returned {result} with {count} words"
            )));
        }
        let page_size = libc::sysconf(libc::_SC_PAGESIZE);
        let page_size = u64::try_from(page_size)
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| io::Error::other("invalid page size"))?;
        // Free already includes speculative pages. File-backed pages are
        // reclaimable; don't count compressed or arbitrary anonymous pages.
        let available = (u64::from(stats.free_count) + u64::from(stats.external_page_count))
            .checked_mul(page_size)
            .ok_or_else(|| io::Error::other("RAM counter overflow"))?
            .min(total);
        Ok((total, available))
    }
}
