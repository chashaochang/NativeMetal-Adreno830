// SPDX-License-Identifier: BSD-2-Clause-Patent
//! XNU `AGXAccelerator` `0x4147` tunnel transport + macOS IOKit FFI + testable Mock transport.

use std::collections::BTreeMap;
use std::mem::size_of;

use native_metal_schema::{
    ADRENO740_CHIP_ID, ADRENO740_GMEM_BASE, ADRENO740_GMEM_BYTES, ADRENO740_HIGHEST_BANK_BIT,
    ADRENO740_MACROTILE_MODE, ADRENO740_UBWC_SWIZZLE, ADRENO740_UBWC_VERSION,
    ADRENO740_UCHE_TRAP_BASE, ADRENO740_VA_SIZE, ADRENO740_VA_START, GOP_SCANOUT_HEIGHT,
    GOP_SCANOUT_STRIDE_BYTES, GOP_SCANOUT_TOTAL_BYTES, GOP_SCANOUT_WIDTH,
};

use crate::abi::{
    access_flags, as_bytes, device_flags, manifest_flags, method, params_flags, status_page,
    NativeAdrenoAbiBoAlloc, NativeAdrenoAbiBoAllocReply, NativeAdrenoAbiBoCpuMap,
    NativeAdrenoAbiBoCpuMapReply, NativeAdrenoAbiBoCpuUnmap, NativeAdrenoAbiBoFree,
    NativeAdrenoAbiBoImport, NativeAdrenoAbiBoMap, NativeAdrenoAbiBoMapReply,
    NativeAdrenoAbiDeviceInfo, NativeAdrenoAbiParams, NativeAdrenoAbiQueueReply,
    NativeAdrenoAbiStatus, NativeAdrenoAbiSubmit, NativeAdrenoAbiSubmitAccessLegacy,
    NativeAdrenoAbiSubmitManifest, NativeAdrenoAbiSubmitManifestFlexHdr, NativeAdrenoAbiSubmitReply,
    NativeAdrenoAbiSurfaceGenQuery,
    NativeAdrenoAbiSurfaceGenReply, NativeAdrenoAbiTimestamp, NativeAdrenoAbiWaitFence,
    NativeAdrenoSharedStatus, NgpMode, NATIVE_ADRENO_ABI_MAX_MANIFEST_ACCESSES,
    NATIVE_ADRENO_ABI_MAX_MANIFEST_FLEX_ACCESSES, NATIVE_ADRENO_ABI_MAX_MANIFEST_FLEX_BUFFERS,
    NATIVE_ADRENO_ABI_MAX_MANIFEST_FLEX_ENTRIES, NATIVE_ADRENO_ABI_MAX_MANIFEST_FLEX_WIRE_BYTES,
    NATIVE_ADRENO_ABI_MAX_MANIFEST_LEGACY_ACCESSES, NATIVE_ADRENO_ABI_VERSION,
    NATIVE_ADRENO_HANDOFF_BASE, NGP_BGRX8888, NGP_METHOD_MODE, NGP_VERSION,
};
use crate::XnuAdrenoError;

pub const NATIVE_ADRENO_PROBE_METHOD: u32 = 0xFFFF_FFFF;
pub const NATIVE_ADRENO_MAX_PROBE_SELECTOR: u32 = 256;
pub const NATIVE_ADRENO_MAILBOX_MEMORY_TYPE: u32 = 0xC0DE;
pub const NATIVE_ADRENO_MAILBOX_MAGIC: u32 = 0x4D41_494C; // "MAIL"
pub const NATIVE_ADRENO_MAILBOX_MAX_BYTES: usize = 0x700;
/// Sentinel selector returned by `wait_fence_handle()` on `RedwoodGPU` connections so lock-free
/// fence waits dispatch directly to `kMsmWaitFence` (`0x47`).
pub const REDWOOD_WAIT_FENCE_SELECTOR: u32 = 0x8000_0047;

/// Probes selectors `0..256` to find the first selector admitted by the macOS sandbox
/// profile for `AGXAccelerator` (`NativeAdrenoPublish.cpp:1145-1159`, #179.3).
pub fn discover_tunnel_selector<F>(mut probe_fn: F) -> Option<u32>
where
    F: FnMut(u32) -> i32,
{
    for selector in 0..NATIVE_ADRENO_MAX_PROBE_SELECTOR {
        if probe_fn(selector) == 0 {
            return Some(selector);
        }
    }
    None
}

/// Computes the root BO IOVA for a `kRedwoodSurface (0x7e)` import so that
/// `effective_iova + planeOffsetFromPage` lands at byte 0 + plane offset inside the kernel
/// surface / `s->snapshot` backing.
pub(crate) fn compute_redwood_surface_iova(
    base_iova: u64,
    surf_offset: u32,
    surface_offset_from_page: u32,
) -> Option<u64> {
    let pixel0_iova = base_iova.checked_add(u64::from(surf_offset))?;
    if (pixel0_iova & 63) != 0 {
        return None;
    }
    pixel0_iova.checked_sub(u64::from(surface_offset_from_page))
}

#[cfg(any(target_vendor = "apple", test))]
pub(crate) const REDWOOD_SUBMIT_BO_READ: u32 = 0x0001;
#[cfg(any(target_vendor = "apple", test))]
pub(crate) const REDWOOD_SUBMIT_BO_WRITE: u32 = 0x0002;
#[cfg(any(target_vendor = "apple", test))]
pub(crate) const REDWOOD_GPU_SUBMIT_BO_TRACK: u32 = 0x8000;

/// Chooses per-BO flags for `RedwoodGPU` `K_MSM_GEM_SUBMIT` and returns the next tracked
/// `cpu_tag` to store upon successful submission (`surface_last_cpu_tag`).
#[cfg(any(target_vendor = "apple", test))]
pub(crate) fn select_redwood_submit_bo_flags(
    is_surface: bool,
    is_write: bool,
    cpu_tag: u64,
    last_cpu_tag: Option<u64>,
) -> (u32, Option<u64>) {
    let mut flags = REDWOOD_SUBMIT_BO_READ | if is_write { REDWOOD_SUBMIT_BO_WRITE } else { 0 };
    if is_surface {
        if cpu_tag != 0 && last_cpu_tag == Some(cpu_tag) {
            flags |= REDWOOD_GPU_SUBMIT_BO_TRACK;
            (flags, Some(cpu_tag))
        } else {
            (flags, if cpu_tag != 0 { Some(cpu_tag) } else { None })
        }
    } else if cpu_tag != 0 {
        flags |= REDWOOD_GPU_SUBMIT_BO_TRACK;
        (flags, Some(cpu_tag))
    } else {
        (flags, None)
    }
}

pub trait XnuAdrenoTransport: Send {
    /// Executes a tunneled `NativeAdrenoABI` v2 method (`magic = 'NTNL', method, input`)
    /// through an admitted `AGXAccelerator` `0x4147` selector (or `0xC0DE` mailbox fallback).
    fn call_tunnel(
        &mut self,
        abi_method: u32,
        input: &[u8],
        output: &mut [u8],
    ) -> Result<usize, XnuAdrenoError>;

    /// Maps a BO's CPU view (`IOConnectMapMemory64` using token returned by `BoCpuMap`).
    fn map_cpu_view(&mut self, token: u32) -> Result<(*mut u8, usize), XnuAdrenoError>;

    /// Unmaps a previously mapped BO CPU view (`IOConnectUnmapMemory64`).
    fn unmap_cpu_view(&mut self, token: u32, addr: *mut u8) -> Result<(), XnuAdrenoError>;

    /// Returns whether this transport supports full-size `NativeAdrenoAbiSubmit` (3104 B).
    /// The single-page `0xC0DE` mailbox is capped at `0x700` (1792 B) and cannot submit IBs (`C2-P0.1`).
    fn supports_submit(&self) -> bool {
        true
    }

    /// Maps the read-only shared fence/status page (`NativeAdrenoStatusPageType = 'STAT'`) when
    /// advertised via `params_flags::STATUS_PAGE` (`M4.9 R2-1`).
    fn map_status_page(&mut self) -> Option<*const NativeAdrenoSharedStatus> {
        None
    }

    /// Unmaps a previously mapped shared status page.
    fn unmap_status_page(&mut self, _ptr: *const NativeAdrenoSharedStatus) {}

    /// Attempts to import an `IOSurface` via `RedwoodGPU` `kRedwoodSurface (0x7e)`.
    /// Returns `Ok(Some((handle, effective_iova)))` on success or `Ok(None)` to fall back to `kRedwoodHost`.
    fn try_import_iosurface(
        &mut self,
        _iosurface_id: u32,
        _surface_offset_from_page: u32,
        _host_addr: u64,
        _bytes: u64,
    ) -> Result<Option<(u64, u64)>, XnuAdrenoError> {
        Ok(None)
    }

    /// True when RO host-imported BOs inherit WB inner-shareable SMMU coherence under
    /// `OWNED_COHERENT` (UniXNU `NativeAdrenoUserClient`), false on `RedwoodGPU` where
    /// `kRedwoodSurface`/`kRedwoodHost` map non-coherent and MUST stay in submit manifests.
    fn imported_ro_is_coherent(&self) -> bool {
        true
    }
}

// ============================================================================
// Real macOS / XNU IOKit Transport (`AGXAccelerator` open type 0x4147 + `RedwoodGPU`)
// ============================================================================
#[cfg(target_vendor = "apple")]
pub mod iokit {
    use core::ffi::{c_char, c_void};
    use core::mem::size_of;
    use core::ptr::{read_volatile, write_volatile};
    use core::sync::atomic::{fence, Ordering};
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::Duration;

    use super::*;
    use crate::abi::{
        access_flags, as_bytes, as_bytes_mut, device_flags, manifest_flags, method, params_flags,
        status_page, NativeAdrenoAbiBoAlloc, NativeAdrenoAbiBoAllocReply, NativeAdrenoAbiBoCpuMap,
        NativeAdrenoAbiBoCpuMapReply, NativeAdrenoAbiBoFree, NativeAdrenoAbiBoImport,
        NativeAdrenoAbiBoMap, NativeAdrenoAbiBoMapReply, NativeAdrenoAbiDeviceInfo,
        NativeAdrenoAbiParams, NativeAdrenoAbiQueueReply, NativeAdrenoAbiStatus,
        NativeAdrenoAbiSubmitAccess, NativeAdrenoAbiSubmitAccessLegacy,
        NativeAdrenoAbiSubmitBuffer, NativeAdrenoAbiSubmitManifest,
        NativeAdrenoAbiSubmitManifestFlexHdr, NativeAdrenoAbiSubmitReply,
        NativeAdrenoAbiTimestamp, NativeAdrenoAbiWaitFence, NATIVE_ADRENO_ABI_MAX_MANIFEST_ACCESSES,
        NATIVE_ADRENO_ABI_MAX_MANIFEST_FLEX_ACCESSES, NATIVE_ADRENO_ABI_MAX_MANIFEST_FLEX_BUFFERS,
        NATIVE_ADRENO_ABI_MAX_MANIFEST_LEGACY_ACCESSES, NATIVE_ADRENO_ABI_VERSION,
        NATIVE_ADRENO_PLUGIN_OPEN_TYPE, NATIVE_ADRENO_SUBMIT_SCOPED_IMPORTS,
        NATIVE_ADRENO_SUBMIT_SCOPED_IMPORT_MASK, NATIVE_ADRENO_TUNNEL_MAGIC,
    };

    pub type KernReturn = i32;
    pub type IoReturn = i32;
    pub type MachPort = u32;
    pub type IoService = MachPort;
    pub type IoConnect = MachPort;
    pub type MachVmAddress = u64;
    pub type MachVmSize = u64;

    const KERN_SUCCESS: KernReturn = 0;
    const K_IORETURN_BAD_ARGUMENT: IoReturn = 0xe000_02c2u32 as i32;
    const K_IO_RETURN_TIMEOUT: IoReturn = 0xe000_02d6u32 as i32;
    const K_IO_MAP_ANYWHERE: u32 = 1;
    const K_IO_MAP_DEFAULT_CACHE: u32 = 0x0;
    const K_IO_MAP_WRITECOMBINE_CACHE: u32 = 0x0400;

    // RedwoodGPU / Linux MSM DRM selectors (`RedwoodGPU.cpp:108-126`).
    const K_DRM_GEM_CLOSE: u32 = 0x09;
    const K_MSM_GET_PARAM: u32 = 0x40;
    const K_MSM_GEM_NEW: u32 = 0x42;
    const K_MSM_GEM_INFO: u32 = 0x43;
    const K_MSM_GEM_SUBMIT: u32 = 0x46;
    const K_MSM_WAIT_FENCE: u32 = 0x47;
    const K_MSM_SUBMITQUEUE_NEW: u32 = 0x4a;
    const K_MSM_SUBMITQUEUE_CLOSE: u32 = 0x4b;
    const K_REDWOOD_HOST: u32 = 0x7c;
    const K_REDWOOD_SURFACE: u32 = 0x7e;

    // MSM parameter IDs (`hakios_dada_gpu.c:2361`).
    const MSM_PARAM_GMEM_SIZE: u32 = 0x02;
    const MSM_PARAM_CHIP_ID: u32 = 0x03;
    const MSM_PARAM_TIMESTAMP: u32 = 0x05;
    const MSM_PARAM_GMEM_BASE: u32 = 0x06;
    const MSM_PARAM_FAULTS: u32 = 0x09;
    const MSM_PARAM_SUSPENDS: u32 = 0x0a;
    const MSM_PARAM_HIGHEST_BANK_BIT: u32 = 0x10;
    const MSM_PARAM_UBWC_SWIZZLE: u32 = 0x12;
    const MSM_PARAM_MACROTILE_MODE: u32 = 0x13;
    const MSM_PARAM_UCHE_TRAP_BASE: u32 = 0x14;
    const MSM_PARAM_CACHED_COHERENT: u32 = 0x18;

    const MSM_BO_WC: u32 = 0x0002_0000;
    const MSM_BO_CACHED_COHERENT: u32 = 0x0008_0000;
    const MSM_INFO_GET_IOVA: u32 = 1;
    const MSM_SUBMIT_CMD_BUF: u32 = 1;
    const MSM_SUBMIT_BO_READ: u32 = REDWOOD_SUBMIT_BO_READ;
    const MSM_SUBMIT_BO_WRITE: u32 = REDWOOD_SUBMIT_BO_WRITE;
    const GPU_SUBMIT_BO_TRACK: u32 = REDWOOD_GPU_SUBMIT_BO_TRACK;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct MsmTimespec {
        seconds: i64,
        nanoseconds: i64,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct MsmParam {
        pipe: u32,
        param: u32,
        value: u64,
        len: u32,
        pad: u32,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct MsmGemNew {
        size: u64,
        flags: u32,
        handle: u32,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct MsmGemInfo {
        handle: u32,
        info: u32,
        value: u64,
        len: u32,
        pad: u32,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct MsmGemSubmitCmd {
        cmd_type: u32,
        submit_idx: u32,
        submit_offset: u32,
        size: u32,
        pad: u32,
        nr_relocs: u32,
        relocs: u64,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct MsmGemSubmitBo {
        flags: u32,
        handle: u32,
        presumed: u64,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct MsmGemSubmit {
        flags: u32,
        fence: u32,
        nr_bos: u32,
        nr_cmds: u32,
        bos: u64,
        cmds: u64,
        fence_fd: i32,
        queueid: u32,
        in_syncobjs: u64,
        out_syncobjs: u64,
        nr_in_syncobjs: u32,
        nr_out_syncobjs: u32,
        syncobj_stride: u32,
        pad: u32,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct MsmWaitFence {
        fence: u32,
        flags: u32,
        timeout: MsmTimespec,
        queueid: u32,
        pad: u32,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct MsmSubmitQueue {
        flags: u32,
        prio: u32,
        id: u32,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct DrmGemClose {
        handle: u32,
        pad: u32,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct RedwoodHost {
        address: u64,
        bytes: u64,
        handle: u32,
        flags: u32,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct RedwoodSurface {
        surface: u32,
        handle: u32,
        size: u64,
        offset: u32,
        row_bytes: u32,
        width: u32,
        height: u32,
        pixel_format: u32,
        planes: u32,
    }

    const _: () = {
        assert!(size_of::<MsmTimespec>() == 16);
        assert!(size_of::<MsmParam>() == 24);
        assert!(size_of::<MsmGemNew>() == 16);
        assert!(size_of::<MsmGemInfo>() == 24);
        assert!(size_of::<MsmGemSubmitCmd>() == 32);
        assert!(size_of::<MsmGemSubmitBo>() == 16);
        assert!(size_of::<MsmGemSubmit>() == 72);
        assert!(size_of::<MsmWaitFence>() == 32);
        assert!(size_of::<MsmSubmitQueue>() == 12);
        assert!(size_of::<DrmGemClose>() == 8);
        assert!(size_of::<RedwoodHost>() == 24);
        assert!(size_of::<RedwoodSurface>() == 40);
    };

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct MachTimebaseInfo {
        numer: u32,
        denom: u32,
    }

    unsafe extern "C" {
        fn mach_continuous_time() -> u64;
        fn mach_timebase_info(info: *mut MachTimebaseInfo) -> i32;
    }

    fn redwood_continuous_time_ns() -> u64 {
        static TIMEBASE: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
        let &(numer, denom) = TIMEBASE.get_or_init(|| {
            let mut info = MachTimebaseInfo::default();
            let kr = unsafe { mach_timebase_info(&mut info) };
            if kr == 0 && info.numer != 0 && info.denom != 0 {
                (info.numer, info.denom)
            } else {
                (1, 1)
            }
        });
        let ticks = unsafe { mach_continuous_time() };
        ((u128::from(ticks) * u128::from(numer)) / u128::from(denom)) as u64
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn mach_task_self() -> MachPort;
        fn IOServiceMatching(name: *const c_char) -> *mut c_void;
        fn IOServiceGetMatchingService(main_port: MachPort, matching: *mut c_void) -> IoService;
        fn IOObjectConformsTo(object: MachPort, class_name: *const c_char) -> i32;
        fn IOObjectRelease(object: MachPort) -> KernReturn;
        fn IOServiceOpen(
            service: IoService,
            owning_task: MachPort,
            open_type: u32,
            connect: *mut IoConnect,
        ) -> KernReturn;
        fn IOServiceClose(connect: IoConnect) -> KernReturn;
        fn IOConnectCallStructMethod(
            connection: IoConnect,
            selector: u32,
            input_struct: *const u8,
            input_struct_cnt: usize,
            output_struct: *mut u8,
            output_struct_cnt: *mut usize,
        ) -> KernReturn;
        fn IOConnectMapMemory64(
            connect: IoConnect,
            memory_type: u32,
            into_task: MachPort,
            at_address: *mut MachVmAddress,
            of_size: *mut MachVmSize,
            options: u32,
        ) -> KernReturn;
        fn IOConnectUnmapMemory64(
            connect: IoConnect,
            memory_type: u32,
            from_task: MachPort,
            at_address: MachVmAddress,
        ) -> KernReturn;
    }

    #[derive(Default)]
    struct RedwoodState {
        queue_id: u32,
        wait_connect: IoConnect,
        iocoher_probed: bool,
        iocoher_ready: bool,
        bo_iova: BTreeMap<u32, u64>,
        bo_sizes: BTreeMap<u32, u64>,
        cached_handles: BTreeSet<u32>,
        host_handles: BTreeSet<u32>,
        surface_handles: BTreeSet<u32>,
        surface_refcount: BTreeMap<u32, u32>,
        surface_last_cpu_tag: BTreeMap<u32, u64>,
    }

    /// Opens a single process-wide dedicated `RedwoodGPU` `io_connect_t` solely for `K_MSM_WAIT_FENCE`.
    /// On XNU, `IOUserClient::callExternalMethod` holds `lck_rw_lock_shared(&client->lock)` while
    /// `gpuWaitLockFree` sleeps waiting for the GPU, whereas `IOConnectMapMemory64`/`UnmapMemory64`
    /// takes `lck_rw_lock_exclusive(&client->lock)` on the same client. Separating fence waits onto
    /// a dedicated client eliminates 5-8 ms writer stalls on `display.primary`.
    /// Kill-switch: `NM_V2_REDWOOD_SHARE_WAIT_CONNECT=1`.
    fn redwood_wait_connect() -> Option<IoConnect> {
        static WAIT_CONN: std::sync::OnceLock<IoConnect> = std::sync::OnceLock::new();
        let conn = *WAIT_CONN.get_or_init(|| {
            if std::env::var("NM_V2_REDWOOD_SHARE_WAIT_CONNECT").as_deref() == Ok("1") {
                return 0;
            }
            let matching = unsafe { IOServiceMatching(c"RedwoodGPU".as_ptr()) };
            if matching.is_null() {
                return 0;
            }
            let svc = unsafe { IOServiceGetMatchingService(0, matching) };
            if svc == 0 {
                return 0;
            }
            let mut wconn: IoConnect = 0;
            let kr = unsafe { IOServiceOpen(svc, mach_task_self(), 0, &mut wconn) };
            unsafe {
                let _ = IOObjectRelease(svc);
            }
            if kr == KERN_SUCCESS
                && wconn != 0
                && redwood_get_param(wconn, MSM_PARAM_CHIP_ID, method::GET_DEVICE_INFO).is_ok()
            {
                return wconn;
            }
            if wconn != 0 {
                unsafe {
                    let _ = IOServiceClose(wconn);
                }
            }
            0
        });
        if conn != 0 { Some(conn) } else { None }
    }

    fn probe_redwood_iocoher(connect: IoConnect, rw: &mut RedwoodState) -> bool {
        if !rw.iocoher_probed {
            static NO_COHER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            let disabled = *NO_COHER.get_or_init(|| {
                std::env::var("NM_V2_REDWOOD_NO_CACHED_COHERENT").as_deref() == Ok("1")
            });
            rw.iocoher_ready = if disabled {
                false
            } else {
                matches!(
                    redwood_get_param(connect, MSM_PARAM_CACHED_COHERENT, method::QUERY),
                    Ok(v) if v != 0
                )
            };
            rw.iocoher_probed = true;
        }
        rw.iocoher_ready
    }

    enum TransportChannel {
        Tunnel { selector: u32 },
        Mailbox { base: *mut u32, seq: u32, poisoned: bool },
        Redwood(RedwoodState),
    }

    pub struct IoKitAdrenoTransport {
        connect: IoConnect,
        channel: TransportChannel,
    }

    // SAFETY: Exclusively owned behind `&mut self` (and `Mutex` in `NmV2Device`).
    unsafe impl Send for IoKitAdrenoTransport {}

    fn redwood_call_struct<Req, Rep>(
        connect: IoConnect,
        selector: u32,
        abi_method: u32,
        req: &Req,
    ) -> Result<Rep, XnuAdrenoError>
    where
        Req: Copy,
        Rep: Copy + Default,
    {
        let mut rep = Rep::default();
        let mut out_len = size_of::<Rep>();
        let kr = unsafe {
            IOConnectCallStructMethod(
                connect,
                selector,
                (req as *const Req).cast::<u8>(),
                size_of::<Req>(),
                (&mut rep as *mut Rep).cast::<u8>(),
                &mut out_len,
            )
        };
        if kr != KERN_SUCCESS {
            return Err(XnuAdrenoError::IoKitError {
                method: abi_method,
                status: kr,
            });
        }
        Ok(rep)
    }

    fn redwood_get_param(
        connect: IoConnect,
        param: u32,
        abi_method: u32,
    ) -> Result<u64, XnuAdrenoError> {
        let req = MsmParam {
            pipe: 0,
            param,
            value: 0,
            len: 0,
            pad: 0,
        };
        let rep: MsmParam = redwood_call_struct(connect, K_MSM_GET_PARAM, abi_method, &req)?;
        Ok(rep.value)
    }

    fn redwood_get_iova(connect: IoConnect, handle: u32, abi_method: u32) -> Result<u64, XnuAdrenoError> {
        let req = MsmGemInfo {
            handle,
            info: MSM_INFO_GET_IOVA,
            value: 0,
            len: 0,
            pad: 0,
        };
        let rep: MsmGemInfo = redwood_call_struct(connect, K_MSM_GEM_INFO, abi_method, &req)?;
        Ok(rep.value)
    }

    fn wait_fence_redwood(
        connect: IoConnect,
        fence_value: u64,
        timeout_ns: u64,
    ) -> Result<(), XnuAdrenoError> {
        if fence_value == 0 {
            return Ok(());
        }
        let wait_ns = if timeout_ns == 0 {
            5_000_000_000u64
        } else {
            timeout_ns.min(30_000_000_000u64)
        };
        let now_ns = redwood_continuous_time_ns();
        let final_deadline_ns = now_ns.saturating_add(wait_ns);
        loop {
            // RedwoodGPU::millisecondsUntil reads mach_continuous_time(); match that clock exactly.
            let slice_start_ns = redwood_continuous_time_ns();
            let slice_deadline = final_deadline_ns;
            let req = MsmWaitFence {
                fence: fence_value as u32,
                flags: 0,
                timeout: MsmTimespec {
                    seconds: (slice_deadline / 1_000_000_000) as i64,
                    nanoseconds: (slice_deadline % 1_000_000_000) as i64,
                },
                queueid: 0,
                pad: 0,
            };
            let mut out = MsmWaitFence::default();
            let mut out_len = size_of::<MsmWaitFence>();
            let kr = unsafe {
                IOConnectCallStructMethod(
                    connect,
                    K_MSM_WAIT_FENCE,
                    (&req as *const MsmWaitFence).cast::<u8>(),
                    size_of::<MsmWaitFence>(),
                    (&mut out as *mut MsmWaitFence).cast::<u8>(),
                    &mut out_len,
                )
            };
            if kr == KERN_SUCCESS {
                return Ok(());
            }
            // RedwoodGPU clamps individual kMsmWaitFence slices to GPU_PATIENCE_MS (5000 ms).
            if kr == K_IO_RETURN_TIMEOUT {
                let after_ns = redwood_continuous_time_ns();
                let elapsed_ns = after_ns.saturating_sub(slice_start_ns);
                let intended_ns = final_deadline_ns.saturating_sub(slice_start_ns);
                // Anti-spin guard: if we asked the kernel to wait >= 250 ms and it returned
                // TIMEOUT in < 50 ms (e.g. RedwoodGPU gGPUReported==true after a fatal hang),
                // stop immediately instead of busy-spinning at RT priority for 30 s.
                if after_ns < final_deadline_ns
                    && !(intended_ns >= 250_000_000 && elapsed_ns < 50_000_000)
                {
                    continue;
                }
            }
            return Err(XnuAdrenoError::IoKitError {
                method: method::WAIT_FENCE,
                status: kr,
            });
        }
    }

    /// Executes an arbitrary `Tunnel`-mode ABI call directly on an IOKit `io_connect_t` without
    /// requiring `&mut IoKitAdrenoTransport` (used to run blocking `SUBMIT` / `SUBMIT_MANIFEST`
    /// ioctls outside `DeviceInner`'s mutex while serialized by a dedicated submit-ioctl mutex).
    pub fn call_tunnel_raw(
        connect: IoConnect,
        selector: u32,
        abi_method: u32,
        input: &[u8],
        output: &mut [u8],
    ) -> Result<usize, XnuAdrenoError> {
        let total_len = 8 + input.len();
        let mut stack_buf = [0u8; 4096];
        let mut heap_buf: Vec<u8>;
        let send_slice: &[u8] = if total_len <= stack_buf.len() {
            stack_buf[0..4].copy_from_slice(&NATIVE_ADRENO_TUNNEL_MAGIC.to_le_bytes());
            stack_buf[4..8].copy_from_slice(&abi_method.to_le_bytes());
            if !input.is_empty() {
                stack_buf[8..total_len].copy_from_slice(input);
            }
            &stack_buf[..total_len]
        } else {
            heap_buf = Vec::with_capacity(total_len);
            heap_buf.extend_from_slice(&NATIVE_ADRENO_TUNNEL_MAGIC.to_le_bytes());
            heap_buf.extend_from_slice(&abi_method.to_le_bytes());
            heap_buf.extend_from_slice(input);
            &heap_buf
        };
        let mut out_len = output.len();
        let (out_ptr, out_len_ptr) = if out_len == 0 {
            (core::ptr::null_mut(), core::ptr::null_mut())
        } else {
            (output.as_mut_ptr(), &mut out_len as *mut usize)
        };
        let kr: IoReturn = unsafe {
            IOConnectCallStructMethod(
                connect,
                selector,
                send_slice.as_ptr(),
                send_slice.len(),
                out_ptr,
                out_len_ptr,
            )
        };
        if kr != KERN_SUCCESS {
            return Err(XnuAdrenoError::IoKitError {
                method: abi_method,
                status: kr,
            });
        }
        Ok(out_len)
    }

    /// Maps a BO CPU view (`IOConnectMapMemory64`) directly on a `Tunnel`-mode IOKit connection
    /// without requiring mutable access to the owning transport or holding `DeviceInner`.
    pub fn map_cpu_view_raw(
        connect: IoConnect,
        token: u32,
    ) -> Result<(*mut u8, usize), XnuAdrenoError> {
        let mut addr: MachVmAddress = 0;
        let mut size: MachVmSize = 0;
        let kr = unsafe {
            IOConnectMapMemory64(
                connect,
                token,
                mach_task_self(),
                &mut addr,
                &mut size,
                K_IO_MAP_ANYWHERE,
            )
        };
        if kr != KERN_SUCCESS || addr == 0 || size == 0 {
            return Err(XnuAdrenoError::IoKitError {
                method: method::BO_CPU_MAP,
                status: kr,
            });
        }
        Ok((addr as *mut u8, size as usize))
    }

    /// Unmaps a previously mapped BO CPU view directly on a `Tunnel`-mode IOKit connection
    /// without holding `DeviceInner`'s mutex (paired with unlocked `BO_CPU_UNMAP` / `BO_FREE`).
    pub fn unmap_cpu_view_raw(
        connect: IoConnect,
        token: u32,
        addr: *mut u8,
    ) -> Result<(), XnuAdrenoError> {
        let kr = unsafe {
            IOConnectUnmapMemory64(connect, token, mach_task_self(), addr as MachVmAddress)
        };
        if kr != KERN_SUCCESS {
            return Err(XnuAdrenoError::IoKitError {
                method: method::BO_CPU_UNMAP,
                status: kr,
            });
        }
        Ok(())
    }

    /// Executes `NativeAdrenoMethodWaitFence` directly on a `Tunnel`-mode or `RedwoodGPU` IOKit
    /// connection without requiring mutable access to the owning transport, matching `NativeAdrenoPublish.cpp:847`
    /// where `WAIT_FENCE` sleeps outside the kernel lock so other threads are never starved.
    pub fn wait_fence_tunnel_raw(
        connect: IoConnect,
        selector: u32,
        fence_value: u64,
        timeout_ns: u64,
    ) -> Result<(), XnuAdrenoError> {
        if selector == REDWOOD_WAIT_FENCE_SELECTOR {
            return wait_fence_redwood(connect, fence_value, timeout_ns);
        }
        let req = NativeAdrenoAbiWaitFence {
            fence: fence_value,
            timeout_ns,
        };
        let req_bytes = as_bytes(&req);
        let mut buf = [0u8; 8 + core::mem::size_of::<NativeAdrenoAbiWaitFence>()];
        buf[0..4].copy_from_slice(&NATIVE_ADRENO_TUNNEL_MAGIC.to_le_bytes());
        buf[4..8].copy_from_slice(&method::WAIT_FENCE.to_le_bytes());
        buf[8..8 + req_bytes.len()].copy_from_slice(req_bytes);
        let kr: IoReturn = unsafe {
            IOConnectCallStructMethod(
                connect,
                selector,
                buf.as_ptr(),
                buf.len(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            )
        };
        if kr != KERN_SUCCESS {
            return Err(XnuAdrenoError::IoKitError {
                method: method::WAIT_FENCE,
                status: kr,
            });
        }
        Ok(())
    }

    impl IoKitAdrenoTransport {
        fn try_open_redwood_service(existing_connect: IoConnect) -> Option<IoConnect> {
            if existing_connect != 0
                && redwood_get_param(existing_connect, MSM_PARAM_CHIP_ID, method::GET_DEVICE_INFO).is_ok()
            {
                return Some(existing_connect);
            }
            if existing_connect != 0 {
                unsafe {
                    let _ = IOServiceClose(existing_connect);
                }
            }
            let matching = unsafe { IOServiceMatching(c"RedwoodGPU".as_ptr()) };
            if matching.is_null() {
                return None;
            }
            let svc = unsafe { IOServiceGetMatchingService(0, matching) };
            if svc == 0 {
                return None;
            }
            let mut rw_connect: IoConnect = 0;
            let kr = unsafe { IOServiceOpen(svc, mach_task_self(), 0, &mut rw_connect) };
            unsafe {
                let _ = IOObjectRelease(svc);
            }
            if kr == KERN_SUCCESS
                && rw_connect != 0
                && redwood_get_param(rw_connect, MSM_PARAM_CHIP_ID, method::GET_DEVICE_INFO).is_ok()
            {
                return Some(rw_connect);
            }
            if rw_connect != 0 {
                unsafe {
                    let _ = IOServiceClose(rw_connect);
                }
            }
            None
        }

        /// Opens an `AGXAccelerator` (`0x4147` tunnel or `0xC0DE` mailbox) connection, falling back
        /// automatically to RedMagic 10 Pro's live `RedwoodGPU` IOKit service if no `'NTNL'` tunnel
        /// or mailbox responds (e.g. when `Metal.framework` passes `IOAcceleratorES` `sgx`).
        pub fn open(accelerator_service: IoService) -> Result<Self, XnuAdrenoError> {
            let mut connect: IoConnect = 0;
            let mut open_kr: KernReturn = -1;
            if accelerator_service != 0
                && unsafe { IOObjectConformsTo(accelerator_service, c"RedwoodGPU".as_ptr()) } != 0
            {
                let mut rw_connect: IoConnect = 0;
                let kr = unsafe {
                    IOServiceOpen(accelerator_service, mach_task_self(), 0, &mut rw_connect)
                };
                if kr == KERN_SUCCESS
                    && rw_connect != 0
                    && redwood_get_param(rw_connect, MSM_PARAM_CHIP_ID, method::GET_DEVICE_INFO)
                        .is_ok()
                {
                    let mut rw = RedwoodState::default();
                    rw.wait_connect = redwood_wait_connect().unwrap_or(rw_connect);
                    return Ok(Self {
                        connect: rw_connect,
                        channel: TransportChannel::Redwood(rw),
                    });
                }
                if rw_connect != 0 {
                    unsafe {
                        let _ = IOServiceClose(rw_connect);
                    }
                }
            }
            if accelerator_service != 0 {
                open_kr = unsafe {
                    IOServiceOpen(
                        accelerator_service,
                        mach_task_self(),
                        NATIVE_ADRENO_PLUGIN_OPEN_TYPE,
                        &mut connect,
                    )
                };
            }

            let mut last_kr: IoReturn = open_kr;
            let mut mkr: IoReturn = -1;
            if open_kr == KERN_SUCCESS && connect != 0 {
                let mut probe_hdr = [0u8; 8];
                probe_hdr[0..4].copy_from_slice(&NATIVE_ADRENO_TUNNEL_MAGIC.to_le_bytes());
                probe_hdr[4..8].copy_from_slice(&NATIVE_ADRENO_PROBE_METHOD.to_le_bytes());

                if let Some(selector) = discover_tunnel_selector(|s| {
                    let st = unsafe {
                        IOConnectCallStructMethod(
                            connect,
                            s,
                            probe_hdr.as_ptr(),
                            probe_hdr.len(),
                            core::ptr::null_mut(),
                            core::ptr::null_mut(),
                        )
                    };
                    last_kr = st;
                    st
                }) {
                    return Ok(Self {
                        connect,
                        channel: TransportChannel::Tunnel { selector },
                    });
                }

                // No selector in 0..256 admitted by sandbox: try `0xC0DE` mailbox fallback.
                let mut addr: MachVmAddress = 0;
                let mut length: MachVmSize = 0;
                mkr = unsafe {
                    IOConnectMapMemory64(
                        connect,
                        NATIVE_ADRENO_MAILBOX_MEMORY_TYPE,
                        mach_task_self(),
                        &mut addr,
                        &mut length,
                        K_IO_MAP_ANYWHERE,
                    )
                };
                if mkr == KERN_SUCCESS && addr != 0 && length >= 4096 {
                    let base = addr as *mut u32;
                    let magic = unsafe { read_volatile(base) };
                    if magic == NATIVE_ADRENO_MAILBOX_MAGIC {
                        return Ok(Self {
                            connect,
                            channel: TransportChannel::Mailbox {
                                base,
                                seq: 0,
                                poisoned: false,
                            },
                        });
                    }
                    unsafe {
                        let _ = IOConnectUnmapMemory64(
                            connect,
                            NATIVE_ADRENO_MAILBOX_MEMORY_TYPE,
                            mach_task_self(),
                            addr,
                        );
                    }
                }
            }

            if let Some(rw_connect) = Self::try_open_redwood_service(connect) {
                let mut rw = RedwoodState::default();
                rw.wait_connect = redwood_wait_connect().unwrap_or(rw_connect);
                return Ok(Self {
                    connect: rw_connect,
                    channel: TransportChannel::Redwood(rw),
                });
            }

            if accelerator_service == 0 {
                return Err(XnuAdrenoError::InvalidArgument("null accelerator io_service_t"));
            }
            Err(XnuAdrenoError::IoKitError {
                method: if open_kr == KERN_SUCCESS {
                    NATIVE_ADRENO_PROBE_METHOD
                } else {
                    0
                },
                status: if mkr != KERN_SUCCESS && open_kr == KERN_SUCCESS {
                    mkr
                } else {
                    last_kr
                },
            })
        }

        pub const fn raw_connect(&self) -> IoConnect {
            self.connect
        }

        /// Returns `(connect, selector)` if running over direct tunnel or `RedwoodGPU`,
        /// or `None` if using the single-page `0xC0DE` mailbox.
        pub fn wait_fence_handle(&self) -> Option<(IoConnect, u32)> {
            match self.channel {
                TransportChannel::Tunnel { selector } => Some((self.connect, selector)),
                TransportChannel::Redwood(ref rw) => {
                    let wc = if rw.wait_connect != 0 { rw.wait_connect } else { self.connect };
                    Some((wc, REDWOOD_WAIT_FENCE_SELECTOR))
                }
                TransportChannel::Mailbox { .. } => None,
            }
        }

        pub const fn is_mailbox(&self) -> bool {
            matches!(self.channel, TransportChannel::Mailbox { .. })
        }

        fn submit_redwood_with_accesses(
            connect: IoConnect,
            rw: &mut RedwoodState,
            queue: u64,
            wait_fence: u64,
            wait_timeout_ns: u64,
            ibs: &[NativeAdrenoAbiSubmitBuffer],
            accesses: &[(u32, bool, u64)],
            complete: bool,
            has_cpu_tags: bool,
        ) -> Result<u64, XnuAdrenoError> {
            if ibs.is_empty() {
                return Err(XnuAdrenoError::InvalidArgument("redwood SUBMIT empty IBs"));
            }
            if wait_fence != 0 {
                let wc = if rw.wait_connect != 0 { rw.wait_connect } else { connect };
                wait_fence_redwood(wc, wait_fence, wait_timeout_ns)?;
            }

            let mut bos: Vec<MsmGemSubmitBo> = Vec::with_capacity(ibs.len() + accesses.len() + 8);
            let mut bo_idx_by_handle: BTreeMap<u32, u32> = BTreeMap::new();
            let mut cmds: Vec<MsmGemSubmitCmd> = Vec::with_capacity(ibs.len());

            for &ib in ibs {
                let handle = ib.handle as u32;
                let base_iova = *rw.bo_iova.get(&handle).ok_or(XnuAdrenoError::InvalidBoHandle)?;
                let submit_offset = ib
                    .iova
                    .checked_sub(base_iova)
                    .and_then(|d| u32::try_from(d).ok())
                    .ok_or(XnuAdrenoError::InvalidArgument("IB iova below BO base"))?;
                let submit_idx = if let Some(&existing) = bo_idx_by_handle.get(&handle) {
                    existing
                } else {
                    let idx = bos.len() as u32;
                    bos.push(MsmGemSubmitBo {
                        flags: MSM_SUBMIT_BO_READ,
                        handle,
                        presumed: base_iova,
                    });
                    bo_idx_by_handle.insert(handle, idx);
                    idx
                };
                cmds.push(MsmGemSubmitCmd {
                    cmd_type: MSM_SUBMIT_CMD_BUF,
                    submit_idx,
                    submit_offset,
                    size: ib.bytes as u32,
                    pad: 0,
                    nr_relocs: 0,
                    relocs: 0,
                });
            }

            let mut pending_surface_tags: Vec<(u32, Option<u64>)> = Vec::new();
            for &(handle, is_write, cpu_tag) in accesses {
                if handle == 0 {
                    continue;
                }
                let Some(&presumed) = rw.bo_iova.get(&handle) else {
                    continue;
                };
                let is_surface = rw.surface_handles.contains(&handle);
                let eff_tag = if has_cpu_tags { cpu_tag } else { 0 };
                let last_tag = if is_surface {
                    rw.surface_last_cpu_tag.get(&handle).copied()
                } else {
                    None
                };
                let (bo_flags, next_tag) =
                    select_redwood_submit_bo_flags(is_surface, is_write, eff_tag, last_tag);
                if is_surface {
                    pending_surface_tags.push((handle, next_tag));
                }
                if let Some(&idx) = bo_idx_by_handle.get(&handle) {
                    if is_write {
                        bos[idx as usize].flags |= MSM_SUBMIT_BO_WRITE;
                    }
                    if (bo_flags & GPU_SUBMIT_BO_TRACK) == 0 {
                        bos[idx as usize].flags &= !GPU_SUBMIT_BO_TRACK;
                    }
                } else {
                    let idx = bos.len() as u32;
                    bos.push(MsmGemSubmitBo {
                        flags: bo_flags,
                        handle,
                        presumed,
                    });
                    bo_idx_by_handle.insert(handle, idx);
                }
            }

            if !complete {
                for &handle in rw.host_handles.iter().chain(rw.surface_handles.iter()) {
                    if let Some(&idx) = bo_idx_by_handle.get(&handle) {
                        bos[idx as usize].flags &= !GPU_SUBMIT_BO_TRACK;
                    } else {
                        let idx = bos.len() as u32;
                        bos.push(MsmGemSubmitBo {
                            flags: MSM_SUBMIT_BO_READ | MSM_SUBMIT_BO_WRITE,
                            handle,
                            presumed: *rw.bo_iova.get(&handle).unwrap_or(&0),
                        });
                        bo_idx_by_handle.insert(handle, idx);
                    }
                    if rw.surface_handles.contains(&handle) {
                        pending_surface_tags.push((handle, None));
                    }
                }
            }

            let req = MsmGemSubmit {
                flags: 0,
                fence: 0,
                nr_bos: bos.len() as u32,
                nr_cmds: cmds.len() as u32,
                bos: bos.as_ptr() as u64,
                cmds: cmds.as_ptr() as u64,
                fence_fd: -1,
                queueid: if queue != 0 { queue as u32 } else { rw.queue_id },
                in_syncobjs: 0,
                out_syncobjs: 0,
                nr_in_syncobjs: 0,
                nr_out_syncobjs: 0,
                syncobj_stride: 0,
                pad: 0,
            };
            #[cfg(target_arch = "aarch64")]
            unsafe {
                core::arch::asm!("dsb sy", options(nostack, preserves_flags));
            }
            let rep: MsmGemSubmit =
                redwood_call_struct(connect, K_MSM_GEM_SUBMIT, method::SUBMIT, &req)?;
            if rep.fence == 0 {
                return Err(XnuAdrenoError::IoKitError {
                    method: method::SUBMIT,
                    status: -536_870_212,
                });
            }
            for (handle, tag_opt) in pending_surface_tags {
                match tag_opt {
                    Some(t) => {
                        rw.surface_last_cpu_tag.insert(handle, t);
                    }
                    None => {
                        rw.surface_last_cpu_tag.remove(&handle);
                    }
                }
            }
            Ok(u64::from(rep.fence))
        }

        fn call_redwood(
            connect: IoConnect,
            rw: &mut RedwoodState,
            abi_method: u32,
            input: &[u8],
            output: &mut [u8],
        ) -> Result<usize, XnuAdrenoError> {
            fn write_out<T: crate::abi::AbiWirePod>(val: &T, output: &mut [u8]) -> Result<usize, XnuAdrenoError> {
                let bytes = as_bytes(val);
                if output.len() < bytes.len() {
                    return Err(XnuAdrenoError::AbiMismatch("redwood output buffer too small"));
                }
                output[..bytes.len()].copy_from_slice(bytes);
                Ok(bytes.len())
            }
            fn read_in<T: crate::abi::AbiWirePod + Default>(input: &[u8]) -> Result<T, XnuAdrenoError> {
                if input.len() != size_of::<T>() {
                    return Err(XnuAdrenoError::AbiMismatch("redwood input buffer size mismatch"));
                }
                let mut val = T::default();
                as_bytes_mut(&mut val).copy_from_slice(input);
                Ok(val)
            }

            match abi_method {
                method::QUERY => {
                    let iocoher = probe_redwood_iocoher(connect, rw);
                    let params = NativeAdrenoAbiParams {
                        abi_version: NATIVE_ADRENO_ABI_VERSION,
                        input_bits: 48,
                        output_bits: 48,
                        flags: params_flags::HOST_IMPORT
                            | params_flags::SUBMIT_MANIFEST
                            | params_flags::SUBMIT_MANIFEST_SEED
                            | params_flags::SUBMIT_MANIFEST_FLEX
                            | if iocoher { params_flags::OWNED_COHERENT } else { 0 },
                        max_bo_bytes: 2048u64 * 1024 * 1024,
                    };
                    write_out(&params, output)
                }
                method::GET_DEVICE_INFO => {
                    let iocoher = probe_redwood_iocoher(connect, rw);
                    let chip_id = redwood_get_param(connect, MSM_PARAM_CHIP_ID, method::GET_DEVICE_INFO)? as u32;
                    let gmem_bytes = redwood_get_param(connect, MSM_PARAM_GMEM_SIZE, method::GET_DEVICE_INFO)? as u32;
                    let gmem_base = redwood_get_param(connect, MSM_PARAM_GMEM_BASE, method::GET_DEVICE_INFO)?;
                    let uche_trap_base = redwood_get_param(connect, MSM_PARAM_UCHE_TRAP_BASE, method::GET_DEVICE_INFO)
                        .unwrap_or(0x0001_ffff_ffff_f000);
                    let highest_bank_bit = redwood_get_param(connect, MSM_PARAM_HIGHEST_BANK_BIT, method::GET_DEVICE_INFO)
                        .unwrap_or(16) as u32;
                    let ubwc_swizzle = redwood_get_param(connect, MSM_PARAM_UBWC_SWIZZLE, method::GET_DEVICE_INFO)
                        .unwrap_or(6) as u32;
                    let macrotile_mode = redwood_get_param(connect, MSM_PARAM_MACROTILE_MODE, method::GET_DEVICE_INFO)
                        .unwrap_or(1) as u32;
                    let info = NativeAdrenoAbiDeviceInfo {
                        chip_id,
                        gmem_bytes,
                        gmem_base,
                        uche_trap_base,
                        // Placeholder range (CLIENT_IOVA == 0 means kernel owns VA placement via GET_IOVA).
                        va_start: 0x0000_0001_0000_0000,
                        va_size: 0x0000_0004_0000_0000,
                        highest_bank_bit,
                        ubwc_swizzle,
                        macrotile_mode,
                        ubwc_version: if chip_id >= 0x4405_0000 { 5 } else { 4 },
                        flags: if iocoher { device_flags::CACHED_COHERENT } else { 0 },
                        reserved: 0,
                    };
                    write_out(&info, output)
                }
                method::CREATE_QUEUE => {
                    let req = MsmSubmitQueue {
                        flags: 0,
                        prio: 1,
                        id: 0,
                    };
                    let rep: MsmSubmitQueue =
                        redwood_call_struct(connect, K_MSM_SUBMITQUEUE_NEW, method::CREATE_QUEUE, &req)?;
                    rw.queue_id = rep.id;
                    let qrep = NativeAdrenoAbiQueueReply {
                        queue: u64::from(rep.id),
                    };
                    write_out(&qrep, output)
                }
                method::CLOSE_QUEUE => {
                    let q: crate::abi::NativeAdrenoAbiQueue = read_in(input)?;
                    let req = MsmSubmitQueue {
                        flags: 0,
                        prio: 0,
                        id: q.queue as u32,
                    };
                    let _: MsmSubmitQueue =
                        redwood_call_struct(connect, K_MSM_SUBMITQUEUE_CLOSE, method::CLOSE_QUEUE, &req)?;
                    Ok(0)
                }
                method::GET_STATUS => {
                    let faults = redwood_get_param(connect, MSM_PARAM_FAULTS, method::GET_STATUS).unwrap_or(0);
                    let suspends = redwood_get_param(connect, MSM_PARAM_SUSPENDS, method::GET_STATUS).unwrap_or(0);
                    let st = NativeAdrenoAbiStatus { faults, suspends };
                    write_out(&st, output)
                }
                method::GET_TIMESTAMP => {
                    let ticks = redwood_get_param(connect, MSM_PARAM_TIMESTAMP, method::GET_TIMESTAMP)?;
                    let ts = NativeAdrenoAbiTimestamp { ticks };
                    write_out(&ts, output)
                }
                method::BO_ALLOC => {
                    let req: NativeAdrenoAbiBoAlloc = read_in(input)?;
                    let want_coherent = probe_redwood_iocoher(connect, rw);
                    let mut got_coherent = want_coherent;
                    let gem_req = MsmGemNew {
                        size: req.bytes,
                        flags: if want_coherent {
                            MSM_BO_CACHED_COHERENT
                        } else {
                            MSM_BO_WC
                        },
                        handle: 0,
                    };
                    let gem_rep: MsmGemNew = match redwood_call_struct(
                        connect,
                        K_MSM_GEM_NEW,
                        method::BO_ALLOC,
                        &gem_req,
                    ) {
                        Ok(r) => r,
                        Err(_) if want_coherent => {
                            got_coherent = false;
                            let wc_req = MsmGemNew {
                                size: req.bytes,
                                flags: MSM_BO_WC,
                                handle: 0,
                            };
                            redwood_call_struct(connect, K_MSM_GEM_NEW, method::BO_ALLOC, &wc_req)?
                        }
                        Err(e) => return Err(e),
                    };
                    let handle = gem_rep.handle;
                    let iova = match redwood_get_iova(connect, handle, method::BO_ALLOC) {
                        Ok(va) => va,
                        Err(e) => {
                            let close = DrmGemClose { handle, pad: 0 };
                            let _: Result<DrmGemClose, _> =
                                redwood_call_struct(connect, K_DRM_GEM_CLOSE, method::BO_FREE, &close);
                            return Err(e);
                        }
                    };
                    rw.bo_iova.insert(handle, iova);
                    rw.bo_sizes.insert(handle, req.bytes);
                    if got_coherent {
                        rw.cached_handles.insert(handle);
                    }
                    let rep = NativeAdrenoAbiBoAllocReply {
                        handle: u64::from(handle),
                    };
                    write_out(&rep, output)
                }
                method::BO_IMPORT => {
                    let req: NativeAdrenoAbiBoImport = read_in(input)?;
                    let host_req = RedwoodHost {
                        address: req.address,
                        bytes: req.bytes,
                        handle: 0,
                        flags: 0,
                    };
                    let host_rep: RedwoodHost =
                        redwood_call_struct(connect, K_REDWOOD_HOST, method::BO_IMPORT, &host_req)?;
                    let handle = host_rep.handle;
                    let iova = match redwood_get_iova(connect, handle, method::BO_IMPORT) {
                        Ok(va) => va,
                        Err(e) => {
                            let close = DrmGemClose { handle, pad: 0 };
                            let _: Result<DrmGemClose, _> =
                                redwood_call_struct(connect, K_DRM_GEM_CLOSE, method::BO_FREE, &close);
                            return Err(e);
                        }
                    };
                    rw.bo_iova.insert(handle, iova);
                    rw.bo_sizes.insert(handle, req.bytes);
                    rw.host_handles.insert(handle);
                    let rep = NativeAdrenoAbiBoAllocReply {
                        handle: u64::from(handle),
                    };
                    write_out(&rep, output)
                }
                method::BO_MAP => {
                    let req: NativeAdrenoAbiBoMap = read_in(input)?;
                    let handle = req.handle as u32;
                    if (rw.host_handles.contains(&handle) || rw.surface_handles.contains(&handle))
                        && req.writeback != 0
                    {
                        return Err(XnuAdrenoError::IoKitError {
                            method: method::BO_MAP,
                            status: K_IORETURN_BAD_ARGUMENT,
                        });
                    }
                    let iova = *rw.bo_iova.get(&handle).ok_or(XnuAdrenoError::InvalidBoHandle)?;
                    let rep = NativeAdrenoAbiBoMapReply { iova };
                    write_out(&rep, output)
                }
                method::BO_CPU_MAP => {
                    let req: NativeAdrenoAbiBoCpuMap = read_in(input)?;
                    let handle = req.handle as u32;
                    let bytes = *rw.bo_sizes.get(&handle).ok_or(XnuAdrenoError::InvalidBoHandle)?;
                    let rep = NativeAdrenoAbiBoCpuMapReply {
                        token: handle,
                        reserved: 0,
                        bytes,
                    };
                    write_out(&rep, output)
                }
                method::BO_CPU_UNMAP => Ok(0),
                method::BO_FREE => {
                    let req: NativeAdrenoAbiBoFree = read_in(input)?;
                    let handle = req.handle as u32;
                    if let Some(rc) = rw.surface_refcount.get_mut(&handle) {
                        if *rc > 1 {
                            *rc -= 1;
                            return Ok(0);
                        }
                        rw.surface_refcount.remove(&handle);
                    }
                    let close = DrmGemClose { handle, pad: 0 };
                    let _: DrmGemClose =
                        redwood_call_struct(connect, K_DRM_GEM_CLOSE, method::BO_FREE, &close)?;
                    rw.bo_iova.remove(&handle);
                    rw.bo_sizes.remove(&handle);
                    rw.cached_handles.remove(&handle);
                    rw.host_handles.remove(&handle);
                    rw.surface_handles.remove(&handle);
                    rw.surface_last_cpu_tag.remove(&handle);
                    Ok(0)
                }
                method::SUBMIT => {
                    let leg_sz = size_of::<crate::abi::NativeAdrenoAbiSubmit>();
                    let scoped_sz = size_of::<crate::abi::NativeAdrenoAbiSubmitScoped>();
                    if input.len() != leg_sz && input.len() != scoped_sz {
                        return Err(XnuAdrenoError::AbiMismatch("redwood bad SUBMIT size"));
                    }
                    let buffer_count = u32::from_le_bytes(input[0..4].try_into().unwrap()) as usize;
                    let reserved = u32::from_le_bytes(input[4..8].try_into().unwrap());
                    let queue = u64::from_le_bytes(input[8..16].try_into().unwrap());
                    let wait_fence = u64::from_le_bytes(input[16..24].try_into().unwrap());
                    let wait_timeout_ns = u64::from_le_bytes(input[24..32].try_into().unwrap());
                    let max_entries = if input.len() == scoped_sz {
                        crate::abi::NATIVE_ADRENO_ABI_SCOPED_MAX_BUFFERS
                    } else {
                        crate::abi::NATIVE_ADRENO_ABI_MAX_BUFFERS
                    };
                    let scoped_count = if (reserved & NATIVE_ADRENO_SUBMIT_SCOPED_IMPORTS) != 0 {
                        (reserved & NATIVE_ADRENO_SUBMIT_SCOPED_IMPORT_MASK) as usize
                    } else {
                        0
                    };
                    if buffer_count == 0 || buffer_count + scoped_count > max_entries {
                        return Err(XnuAdrenoError::InvalidArgument("redwood SUBMIT buffer count invalid"));
                    }
                    let buf_stride = size_of::<NativeAdrenoAbiSubmitBuffer>();
                    let read_buf = |idx: usize| -> NativeAdrenoAbiSubmitBuffer {
                        let off = 32 + idx * buf_stride;
                        let mut b = NativeAdrenoAbiSubmitBuffer::default();
                        as_bytes_mut(&mut b).copy_from_slice(&input[off..off + buf_stride]);
                        b
                    };

                    let mut ibs = Vec::with_capacity(buffer_count);
                    for i in 0..buffer_count {
                        ibs.push(read_buf(i));
                    }
                    let mut accesses: Vec<(u32, bool, u64)> = Vec::new();
                    let complete = if scoped_count > 0 {
                        for i in buffer_count..(buffer_count + scoped_count) {
                            let imp = read_buf(i);
                            accesses.push((imp.handle as u32, (imp.bytes & 2) != 0, 0));
                        }
                        true
                    } else {
                        false
                    };
                    let fence = Self::submit_redwood_with_accesses(
                        connect,
                        rw,
                        queue,
                        wait_fence,
                        wait_timeout_ns,
                        &ibs,
                        &accesses,
                        complete,
                        false,
                    )?;
                    let srep = NativeAdrenoAbiSubmitReply { fence };
                    write_out(&srep, output)
                }
                method::SUBMIT_MANIFEST => {
                    let req: NativeAdrenoAbiSubmitManifest = read_in(input)?;
                    let n_ib = req.base.buffer_count as usize;
                    let has_cpu_tags = (req.manifest_flags & manifest_flags::HAS_CPU_TAGS) != 0;
                    let max_entries = if has_cpu_tags {
                        NATIVE_ADRENO_ABI_MAX_MANIFEST_ACCESSES
                    } else {
                        NATIVE_ADRENO_ABI_MAX_MANIFEST_LEGACY_ACCESSES
                    };
                    let n_acc = req.access_count as usize;
                    if n_ib == 0
                        || n_ib > crate::abi::NATIVE_ADRENO_ABI_MAX_BUFFERS
                        || n_acc > max_entries
                    {
                        return Err(XnuAdrenoError::IoKitError {
                            method: method::SUBMIT_MANIFEST,
                            status: K_IORETURN_BAD_ARGUMENT,
                        });
                    }
                    let mut accesses: Vec<(u32, bool, u64)> = Vec::with_capacity(n_acc);
                    if has_cpu_tags {
                        for a in &req.accesses[..n_acc] {
                            let is_write = (a.pages_and_flags & access_flags::WRITE) != 0;
                            accesses.push((a.handle as u32, is_write, a.cpu_tag));
                        }
                    } else {
                        let raw_bytes = unsafe {
                            core::slice::from_raw_parts(
                                req.accesses.as_ptr().cast::<u8>(),
                                size_of::<NativeAdrenoAbiSubmitAccessLegacy>()
                                    * NATIVE_ADRENO_ABI_MAX_MANIFEST_LEGACY_ACCESSES,
                            )
                        };
                        for i in 0..n_acc {
                            let mut leg = NativeAdrenoAbiSubmitAccessLegacy::default();
                            let off = i * size_of::<NativeAdrenoAbiSubmitAccessLegacy>();
                            as_bytes_mut(&mut leg).copy_from_slice(
                                &raw_bytes[off..off + size_of::<NativeAdrenoAbiSubmitAccessLegacy>()],
                            );
                            let is_write = (leg.pages_and_flags & access_flags::WRITE) != 0;
                            accesses.push((leg.handle as u32, is_write, 0));
                        }
                    }
                    let complete = (req.manifest_flags & manifest_flags::COMPLETE) != 0;
                    let fence = Self::submit_redwood_with_accesses(
                        connect,
                        rw,
                        req.base.queue,
                        req.base.wait_fence,
                        req.base.wait_timeout_ns,
                        &req.base.buffers[..n_ib],
                        &accesses,
                        complete,
                        has_cpu_tags,
                    )?;
                    let srep = NativeAdrenoAbiSubmitReply { fence };
                    write_out(&srep, output)
                }
                method::SUBMIT_MANIFEST_FLEX => {
                    let hdr_len = size_of::<NativeAdrenoAbiSubmitManifestFlexHdr>();
                    if input.len() < hdr_len {
                        return Err(XnuAdrenoError::IoKitError {
                            method: method::SUBMIT_MANIFEST_FLEX,
                            status: K_IORETURN_BAD_ARGUMENT,
                        });
                    }
                    let mut hdr = NativeAdrenoAbiSubmitManifestFlexHdr::default();
                    as_bytes_mut(&mut hdr).copy_from_slice(&input[..hdr_len]);
                    let n_ib = hdr.buffer_count as usize;
                    let n_acc = hdr.access_count as usize;
                    let ib_stride = size_of::<NativeAdrenoAbiSubmitBuffer>();
                    let acc_stride = size_of::<NativeAdrenoAbiSubmitAccess>();
                    let expected_len = hdr_len + n_ib * ib_stride + n_acc * acc_stride;
                    if n_ib == 0
                        || n_ib > NATIVE_ADRENO_ABI_MAX_MANIFEST_FLEX_BUFFERS
                        || n_acc > NATIVE_ADRENO_ABI_MAX_MANIFEST_FLEX_ACCESSES
                        || input.len() != expected_len
                    {
                        return Err(XnuAdrenoError::IoKitError {
                            method: method::SUBMIT_MANIFEST_FLEX,
                            status: K_IORETURN_BAD_ARGUMENT,
                        });
                    }
                    let mut ibs = Vec::with_capacity(n_ib);
                    for i in 0..n_ib {
                        let off = hdr_len + i * ib_stride;
                        let mut b = NativeAdrenoAbiSubmitBuffer::default();
                        as_bytes_mut(&mut b).copy_from_slice(&input[off..off + ib_stride]);
                        ibs.push(b);
                    }
                    let has_cpu_tags = (hdr.manifest_flags & manifest_flags::HAS_CPU_TAGS) != 0;
                    let acc_base = hdr_len + n_ib * ib_stride;
                    let mut accesses = Vec::with_capacity(n_acc);
                    for i in 0..n_acc {
                        let off = acc_base + i * acc_stride;
                        let mut a = NativeAdrenoAbiSubmitAccess::default();
                        as_bytes_mut(&mut a).copy_from_slice(&input[off..off + acc_stride]);
                        let is_write = (a.pages_and_flags & access_flags::WRITE) != 0;
                        accesses.push((a.handle as u32, is_write, a.cpu_tag));
                    }
                    let complete = (hdr.manifest_flags & manifest_flags::COMPLETE) != 0;
                    let fence = Self::submit_redwood_with_accesses(
                        connect,
                        rw,
                        hdr.queue,
                        hdr.wait_fence,
                        hdr.wait_timeout_ns,
                        &ibs,
                        &accesses,
                        complete,
                        has_cpu_tags,
                    )?;
                    let srep = NativeAdrenoAbiSubmitReply { fence };
                    write_out(&srep, output)
                }
                method::WAIT_FENCE => {
                    let req: NativeAdrenoAbiWaitFence = read_in(input)?;
                    let wc = if rw.wait_connect != 0 { rw.wait_connect } else { connect };
                    wait_fence_redwood(wc, req.fence, req.timeout_ns)?;
                    Ok(0)
                }
                method::SET_METADATA | method::SET_PRIORITY | method::NOTE => Ok(0),
                _ => Err(XnuAdrenoError::UnsupportedMethod(abi_method)),
            }
        }

        fn call_mailbox(
            base: *mut u32,
            seq_slot: &mut u32,
            poisoned: &mut bool,
            abi_method: u32,
            input: &[u8],
            output: &mut [u8],
        ) -> Result<usize, XnuAdrenoError> {
            // P1-2: Once a mailbox RPC times out, nativeAdrenoMailboxPoller may still complete
            // the stale request asynchronously and overwrite the shared page. Poison the channel
            // permanently so subsequent RPCs never read torn or mismatched replies.
            if *poisoned {
                return Err(XnuAdrenoError::IoKitError {
                    method: abi_method,
                    status: -2,
                });
            }
            if input.len() > NATIVE_ADRENO_MAILBOX_MAX_BYTES
                || output.len() > NATIVE_ADRENO_MAILBOX_MAX_BYTES
            {
                return Err(XnuAdrenoError::InvalidArgument(
                    "mailbox payload exceeds 0x700 bytes",
                ));
            }
            unsafe {
                if !input.is_empty() {
                    let in_dst = base.add(0x10).cast::<u8>();
                    core::ptr::copy_nonoverlapping(input.as_ptr(), in_dst, input.len());
                }
                write_volatile(base.add(3), abi_method);
                write_volatile(base.add(5), input.len() as u32);
                write_volatile(base.add(6), output.len() as u32);
                fence(Ordering::SeqCst);
                let next_seq = seq_slot.wrapping_add(1);
                *seq_slot = if next_seq == 0 { 1 } else { next_seq };
                let seq = *seq_slot;
                write_volatile(base.add(1), seq);
                fence(Ordering::SeqCst);

                let mut done = false;
                for _ in 0..6000 {
                    if read_volatile(base.add(2)) == seq {
                        done = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_micros(500));
                }
                if !done {
                    *poisoned = true;
                    return Err(XnuAdrenoError::IoKitError {
                        method: abi_method,
                        status: -2,
                    });
                }
                fence(Ordering::SeqCst);
                let status = read_volatile(base.add(4)) as i32;
                if status != 0 {
                    return Err(XnuAdrenoError::IoKitError {
                        method: abi_method,
                        status,
                    });
                }
                if !output.is_empty() {
                    let out_src = base.add(0x200).cast::<u8>();
                    core::ptr::copy_nonoverlapping(out_src, output.as_mut_ptr(), output.len());
                }
            }
            Ok(output.len())
        }
    }

    impl Drop for IoKitAdrenoTransport {
        fn drop(&mut self) {
            if self.connect != 0 {
                if let TransportChannel::Mailbox { base, .. } = self.channel {
                    if !base.is_null() {
                        unsafe {
                            let _ = IOConnectUnmapMemory64(
                                self.connect,
                                NATIVE_ADRENO_MAILBOX_MEMORY_TYPE,
                                mach_task_self(),
                                base as MachVmAddress,
                            );
                        }
                    }
                } else if let TransportChannel::Redwood(ref rw) = self.channel {
                    if rw.queue_id != 0 {
                        let req = MsmSubmitQueue {
                            flags: 0,
                            prio: 0,
                            id: rw.queue_id,
                        };
                        let _: Result<MsmSubmitQueue, _> =
                            redwood_call_struct(self.connect, K_MSM_SUBMITQUEUE_CLOSE, method::CLOSE_QUEUE, &req);
                    }
                }
                unsafe {
                    let _ = IOServiceClose(self.connect);
                }
                self.connect = 0;
            }
        }
    }

    impl XnuAdrenoTransport for IoKitAdrenoTransport {
        fn supports_submit(&self) -> bool {
            !self.is_mailbox()
        }

        fn call_tunnel(
            &mut self,
            abi_method: u32,
            input: &[u8],
            output: &mut [u8],
        ) -> Result<usize, XnuAdrenoError> {
            match &mut self.channel {
                TransportChannel::Mailbox { base, seq, poisoned } => {
                    Self::call_mailbox(*base, seq, poisoned, abi_method, input, output)
                }
                TransportChannel::Redwood(rw) => {
                    Self::call_redwood(self.connect, rw, abi_method, input, output)
                }
                TransportChannel::Tunnel { selector } => {
                    let total_len = 8 + input.len();
                    let mut stack_buf = [0u8; 4096];
                    let mut heap_buf: Vec<u8>;
                    let send_slice: &[u8] = if total_len <= stack_buf.len() {
                        stack_buf[0..4].copy_from_slice(&NATIVE_ADRENO_TUNNEL_MAGIC.to_le_bytes());
                        stack_buf[4..8].copy_from_slice(&abi_method.to_le_bytes());
                        if !input.is_empty() {
                            stack_buf[8..total_len].copy_from_slice(input);
                        }
                        &stack_buf[..total_len]
                    } else {
                        heap_buf = Vec::with_capacity(total_len);
                        heap_buf.extend_from_slice(&NATIVE_ADRENO_TUNNEL_MAGIC.to_le_bytes());
                        heap_buf.extend_from_slice(&abi_method.to_le_bytes());
                        heap_buf.extend_from_slice(input);
                        &heap_buf
                    };

                    let mut out_len = output.len();
                    let (out_ptr, out_len_ptr) = if out_len == 0 {
                        (core::ptr::null_mut(), core::ptr::null_mut())
                    } else {
                        (output.as_mut_ptr(), &mut out_len as *mut usize)
                    };
                    let kr: IoReturn = unsafe {
                        IOConnectCallStructMethod(
                            self.connect,
                            *selector,
                            send_slice.as_ptr(),
                            send_slice.len(),
                            out_ptr,
                            out_len_ptr,
                        )
                    };
                    if kr != KERN_SUCCESS {
                        return Err(XnuAdrenoError::IoKitError {
                            method: abi_method,
                            status: kr,
                        });
                    }
                    Ok(out_len)
                }
            }
        }

        fn map_cpu_view(&mut self, token: u32) -> Result<(*mut u8, usize), XnuAdrenoError> {
            let cache_opt = match &self.channel {
                TransportChannel::Redwood(rw) => {
                    if rw.cached_handles.contains(&token) {
                        K_IO_MAP_DEFAULT_CACHE
                    } else {
                        K_IO_MAP_WRITECOMBINE_CACHE
                    }
                }
                _ => 0,
            };
            let mut addr: MachVmAddress = 0;
            let mut size: MachVmSize = 0;
            let kr = unsafe {
                IOConnectMapMemory64(
                    self.connect,
                    token,
                    mach_task_self(),
                    &mut addr,
                    &mut size,
                    K_IO_MAP_ANYWHERE | cache_opt,
                )
            };
            if kr != KERN_SUCCESS || addr == 0 || size == 0 {
                return Err(XnuAdrenoError::IoKitError {
                    method: method::BO_CPU_MAP,
                    status: kr,
                });
            }
            Ok((addr as *mut u8, size as usize))
        }

        fn unmap_cpu_view(&mut self, token: u32, addr: *mut u8) -> Result<(), XnuAdrenoError> {
            let kr = unsafe {
                IOConnectUnmapMemory64(self.connect, token, mach_task_self(), addr as MachVmAddress)
            };
            if kr != KERN_SUCCESS {
                return Err(XnuAdrenoError::IoKitError {
                    method: method::BO_CPU_UNMAP,
                    status: kr,
                });
            }
            Ok(())
        }

        fn map_status_page(&mut self) -> Option<*const NativeAdrenoSharedStatus> {
            if matches!(self.channel, TransportChannel::Redwood(_)) {
                return None;
            }
            let mut addr: MachVmAddress = 0;
            let mut size: MachVmSize = 0;
            let kr = unsafe {
                IOConnectMapMemory64(
                    self.connect,
                    status_page::MEMORY_TYPE,
                    mach_task_self(),
                    &mut addr,
                    &mut size,
                    K_IO_MAP_ANYWHERE,
                )
            };
            if kr != KERN_SUCCESS || addr == 0 {
                return None;
            }
            if (size as usize) < size_of::<NativeAdrenoSharedStatus>() {
                unsafe {
                    let _ = IOConnectUnmapMemory64(
                        self.connect,
                        status_page::MEMORY_TYPE,
                        mach_task_self(),
                        addr,
                    );
                }
                return None;
            }
            let ptr = addr as *const NativeAdrenoSharedStatus;
            let (magic, version) = unsafe {
                (
                    core::ptr::read_volatile(&(*ptr).magic),
                    core::ptr::read_volatile(&(*ptr).version),
                )
            };
            if magic != status_page::MAGIC || version != status_page::VERSION {
                unsafe {
                    let _ = IOConnectUnmapMemory64(
                        self.connect,
                        status_page::MEMORY_TYPE,
                        mach_task_self(),
                        addr,
                    );
                }
                return None;
            }
            Some(ptr)
        }

        fn unmap_status_page(&mut self, ptr: *const NativeAdrenoSharedStatus) {
            if !ptr.is_null() && self.connect != 0 {
                unsafe {
                    let _ = IOConnectUnmapMemory64(
                        self.connect,
                        status_page::MEMORY_TYPE,
                        mach_task_self(),
                        ptr as MachVmAddress,
                    );
                }
            }
        }

        fn try_import_iosurface(
            &mut self,
            iosurface_id: u32,
            surface_offset_from_page: u32,
            _host_addr: u64,
            bytes: u64,
        ) -> Result<Option<(u64, u64)>, XnuAdrenoError> {
            if iosurface_id == 0 {
                return Ok(None);
            }
            let TransportChannel::Redwood(rw) = &mut self.channel else {
                return Ok(None);
            };
            let req = RedwoodSurface {
                surface: iosurface_id,
                ..RedwoodSurface::default()
            };
            let Ok(surf_rep) = redwood_call_struct::<RedwoodSurface, RedwoodSurface>(
                self.connect,
                K_REDWOOD_SURFACE,
                method::BO_IMPORT,
                &req,
            ) else {
                return Ok(None);
            };
            let handle = surf_rep.handle;
            if handle == 0 {
                return Ok(None);
            }
            let already_open = rw.surface_refcount.contains_key(&handle);
            let base_iova = match redwood_get_iova(self.connect, handle, method::BO_IMPORT) {
                Ok(va) => va,
                Err(e) => {
                    if !already_open {
                        let close = DrmGemClose { handle, pad: 0 };
                        let _: Result<DrmGemClose, _> =
                            redwood_call_struct(self.connect, K_DRM_GEM_CLOSE, method::BO_FREE, &close);
                    }
                    return Err(e);
                }
            };
            let Some(effective_iova) =
                compute_redwood_surface_iova(base_iova, surf_rep.offset, surface_offset_from_page)
            else {
                if !already_open {
                    let close = DrmGemClose { handle, pad: 0 };
                    let _: Result<DrmGemClose, _> =
                        redwood_call_struct(self.connect, K_DRM_GEM_CLOSE, method::BO_FREE, &close);
                }
                return Ok(None);
            };
            rw.bo_iova.insert(handle, effective_iova);
            rw.bo_sizes.insert(handle, bytes.max(surf_rep.size));
            rw.surface_handles.insert(handle);
            if !already_open {
                rw.surface_last_cpu_tag.remove(&handle);
            }
            *rw.surface_refcount.entry(handle).or_insert(0) += 1;
            Ok(Some((u64::from(handle), effective_iova)))
        }

        fn imported_ro_is_coherent(&self) -> bool {
            !matches!(self.channel, TransportChannel::Redwood(_))
        }
    }
}

// ============================================================================
// Deterministic In-Memory Mock Transport for Offline Host/CI Verification
// ============================================================================
#[derive(Debug)]
struct MockKernelBo {
    bytes: usize,
    iova: Option<u64>,
    imported_ptr: Option<*mut u8>,
    mapped_permissions: u32,
    backing: Vec<u8>,
    cpu_token: Option<u32>,
}

// SAFETY: Used strictly under `&mut self` in single-owner tests.
unsafe impl Send for MockKernelBo {}

pub struct MockXnuTransport {
    pub params_flags: u32,
    pub va_size_override: Option<u64>,
    pub device_flags_override: Option<u32>,
    pub next_kernel_iova: u64,
    pub fail_method: Option<u32>,
    pub fail_map_cpu_view: bool,
    /// When true, mirrors UniXNU `NativeAdrenoVm::preflight` (`aliasClass` check): rejects
    /// `BO_MAP` with `kIOReturnBadArgument` (`-536_870_206`) if another live imported BO covers
    /// overlapping host addresses with different `permissions & WRITE` (RO coherent vs RW non-coherent).
    pub enforce_import_alias_class: bool,
    pub last_mapped_permissions: Option<u32>,
    pub last_mapped_writeback: Option<u32>,
    pub last_mapped_shareability: Option<u32>,
    pub last_mapped_reserved: Option<u32>,
    /// Simulate `RedwoodGPU` `kRedwoodSurface (0x7e)` in `try_import_iosurface`.
    pub mock_redwood_surface_mode: bool,
    pub mock_redwood_surf_offset: u32,
    pub redwood_surface_import_calls: u64,
    pub bo_import_calls: u64,
    pub last_scoped_submit_imports: Vec<(u64, u64)>,
    mock_surface_handles: BTreeMap<u32, u64>,
    mock_surface_refcount: BTreeMap<u64, u32>,
    /// Simulate kernel rejecting WB-IS coherent RW import (e.g. owner_uncached_ WC surface / boot-arg off).
    pub reject_rw_coherent_map: bool,
    /// Simulate kernel `entry->memory.ownerUncached()` (all pages verified VM_MEM_NOT_CACHEABLE / WC).
    pub mock_import_is_uncached: bool,
    pub imported_ro_coherent: bool,
    pub faults: u64,
    pub suspends: u64,
    next_handle: u64,
    next_token: u32,
    next_queue: u64,
    next_fence: u64,
    timestamp_ticks: u64,
    bos: BTreeMap<u64, MockKernelBo>,
    tokens: BTreeMap<u32, u64>,
    pub submitted_ib_count: usize,
    pub submitted_words_total: usize,
    pub last_priority: Option<(u32, u32)>,
    pub get_status_calls: u64,
    pub wait_fence_calls: u64,
    pub manifest_submit_calls: u64,
    /// Method 21 calls that reached the kernel, and those it accepted.
    pub manifest_flex_attempts: u64,
    pub manifest_flex_submit_calls: u64,
    /// Bytes of the last accepted Method 21 record.
    pub last_flex_wire_bytes: usize,
    /// Refuse Method 21 with `kIOReturnUnsupported` although `params_flags` advertises it.
    pub reject_manifest_flex: bool,
    pub last_manifest_flags: u32,
    pub last_manifest_accesses: Vec<(u64, u32, u32, u64)>,
    pub last_submitted_buffers: Vec<crate::abi::NativeAdrenoAbiSubmitBuffer>,
    pub status_page_box: Box<NativeAdrenoSharedStatus>,
    pub auto_retire_status_page: bool,
}

impl Default for MockXnuTransport {
    fn default() -> Self {
        let sp = Box::new(NativeAdrenoSharedStatus {
            magic: status_page::MAGIC,
            version: status_page::VERSION,
            seq: 2,
            flags: status_page::FLAG_IRQ_RETIRE,
            submitted: 0,
            global_retired: 0,
            ring_retired: [0, 0],
            fault_epoch: 0,
            suspends: 0,
            recovery_epoch: 0,
            reserved: [0; 5],
        });
        Self {
            params_flags: params_flags::HOST_IMPORT | params_flags::OWNED_COHERENT,
            va_size_override: None,
            device_flags_override: None,
            next_kernel_iova: 0x0002_0000_0000,
            fail_method: None,
            fail_map_cpu_view: false,
            enforce_import_alias_class: false,
            last_mapped_permissions: None,
            last_mapped_writeback: None,
            last_mapped_shareability: None,
            last_mapped_reserved: None,
            mock_redwood_surface_mode: false,
            mock_redwood_surf_offset: 0,
            redwood_surface_import_calls: 0,
            bo_import_calls: 0,
            last_scoped_submit_imports: Vec::new(),
            mock_surface_handles: BTreeMap::new(),
            mock_surface_refcount: BTreeMap::new(),
            reject_rw_coherent_map: false,
            mock_import_is_uncached: false,
            imported_ro_coherent: true,
            faults: 0,
            suspends: 0,
            next_handle: 1,
            next_token: 100,
            next_queue: 1,
            next_fence: 1,
            timestamp_ticks: 19_200_000,
            bos: BTreeMap::new(),
            tokens: BTreeMap::new(),
            submitted_ib_count: 0,
            submitted_words_total: 0,
            last_priority: None,
            get_status_calls: 0,
            wait_fence_calls: 0,
            manifest_submit_calls: 0,
            manifest_flex_attempts: 0,
            manifest_flex_submit_calls: 0,
            last_flex_wire_bytes: 0,
            reject_manifest_flex: false,
            last_manifest_flags: 0,
            last_manifest_accesses: Vec::new(),
            last_submitted_buffers: Vec::new(),
            status_page_box: sp,
            auto_retire_status_page: true,
        }
    }
}

impl MockXnuTransport {
    pub fn live_bo_count(&self) -> usize {
        self.bos.len()
    }

    pub fn live_cpu_token_count(&self) -> usize {
        self.tokens.len()
    }

    pub fn bo_bytes(&self, handle: u64) -> Option<&[u8]> {
        self.bos.get(&handle).map(|b| b.backing.as_slice())
    }

    pub fn publish_mock_status_page(
        &mut self,
        flags: u32,
        submitted: u32,
        global_retired: u32,
        ring_retired: [u32; 2],
        fault_epoch: u32,
        suspends: u32,
    ) {
        let next_even = self.status_page_box.seq.wrapping_add(2);
        self.status_page_box.seq = next_even.wrapping_sub(1);
        self.status_page_box.flags = flags;
        self.status_page_box.submitted = submitted;
        self.status_page_box.global_retired = global_retired;
        self.status_page_box.ring_retired = ring_retired;
        self.status_page_box.fault_epoch = fault_epoch;
        self.status_page_box.suspends = suspends;
        self.status_page_box.seq = next_even;
    }
}

impl XnuAdrenoTransport for MockXnuTransport {
    fn call_tunnel(
        &mut self,
        abi_method: u32,
        input: &[u8],
        output: &mut [u8],
    ) -> Result<usize, XnuAdrenoError> {
        if self.fail_method == Some(abi_method) {
            return Err(XnuAdrenoError::IoKitError {
                method: abi_method,
                status: -536_870_212, // kIOReturnError
            });
        }
        match abi_method {
            method::QUERY => {
                let p = NativeAdrenoAbiParams {
                    abi_version: NATIVE_ADRENO_ABI_VERSION,
                    input_bits: 48,
                    output_bits: 40,
                    flags: self.params_flags,
                    max_bo_bytes: 512 * 1024 * 1024,
                };
                let b = as_bytes(&p);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            method::GET_DEVICE_INFO => {
                let info = NativeAdrenoAbiDeviceInfo {
                    chip_id: ADRENO740_CHIP_ID,
                    gmem_bytes: ADRENO740_GMEM_BYTES,
                    gmem_base: ADRENO740_GMEM_BASE,
                    uche_trap_base: ADRENO740_UCHE_TRAP_BASE,
                    va_start: ADRENO740_VA_START,
                    va_size: self.va_size_override.unwrap_or(ADRENO740_VA_SIZE),
                    highest_bank_bit: ADRENO740_HIGHEST_BANK_BIT,
                    ubwc_swizzle: ADRENO740_UBWC_SWIZZLE,
                    macrotile_mode: ADRENO740_MACROTILE_MODE,
                    ubwc_version: ADRENO740_UBWC_VERSION,
                    flags: self
                        .device_flags_override
                        .unwrap_or(device_flags::CLIENT_IOVA | device_flags::CACHED_COHERENT),
                    reserved: 0,
                };
                let b = as_bytes(&info);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            method::BO_ALLOC => {
                if input.len() != size_of::<NativeAdrenoAbiBoAlloc>() {
                    return Err(XnuAdrenoError::AbiMismatch("bad BO_ALLOC size"));
                }
                let mut req = NativeAdrenoAbiBoAlloc::default();
                crate::abi::as_bytes_mut(&mut req).copy_from_slice(input);
                if req.bytes == 0 || req.bytes % 4096 != 0 {
                    return Err(XnuAdrenoError::InvalidArgument("BO_ALLOC bytes not 4KiB multiple"));
                }
                let h = self.next_handle;
                self.next_handle += 1;
                self.bos.insert(
                    h,
                    MockKernelBo {
                        bytes: req.bytes as usize,
                        iova: None,
                        imported_ptr: None,
                        mapped_permissions: 0,
                        backing: vec![0u8; req.bytes as usize],
                        cpu_token: None,
                    },
                );
                let rep = NativeAdrenoAbiBoAllocReply { handle: h };
                let b = as_bytes(&rep);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            method::BO_IMPORT => {
                if input.len() != size_of::<NativeAdrenoAbiBoImport>() {
                    return Err(XnuAdrenoError::AbiMismatch("bad BO_IMPORT size"));
                }
                self.bo_import_calls += 1;
                let mut req = NativeAdrenoAbiBoImport::default();
                crate::abi::as_bytes_mut(&mut req).copy_from_slice(input);
                if req.address == 0 || req.address % 4096 != 0 || req.bytes == 0 || req.bytes % 4096 != 0 {
                    return Err(XnuAdrenoError::InvalidArgument("BO_IMPORT unaligned"));
                }
                let h = self.next_handle;
                self.next_handle += 1;
                self.bos.insert(
                    h,
                    MockKernelBo {
                        bytes: req.bytes as usize,
                        iova: None,
                        imported_ptr: Some(req.address as *mut u8),
                        mapped_permissions: 0,
                        backing: Vec::new(),
                        cpu_token: None,
                    },
                );
                let rep = NativeAdrenoAbiBoAllocReply { handle: h };
                let b = as_bytes(&rep);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            #[cfg(test)]
            method::SET_METADATA => {
                use crate::abi::{NativeAdrenoAbiMetadata, NATIVE_ADRENO_ABI_METADATA_BYTES};
                if input.len() != size_of::<NativeAdrenoAbiMetadata>() {
                    return Err(XnuAdrenoError::AbiMismatch("bad metadata size"));
                }
                let mut req = NativeAdrenoAbiMetadata {
                    handle: 0, bytes: 0, reserved: 0, text: [0; NATIVE_ADRENO_ABI_METADATA_BYTES],
                };
                crate::abi::as_bytes_mut(&mut req).copy_from_slice(input);
                if req.bytes != 4 || &req.text[..4] != b"DPUQ" {
                    return Err(XnuAdrenoError::UnsupportedMethod(abi_method));
                }
                if !self.bos.get(&req.handle).is_some_and(|b| b.imported_ptr.is_some()) {
                    return Err(XnuAdrenoError::InvalidBoHandle);
                }
                Ok(0)
            }
            method::BO_MAP => {
                let mut req = NativeAdrenoAbiBoMap::default();
                crate::abi::as_bytes_mut(&mut req).copy_from_slice(input);
                let (imp_ptr, imp_len) = {
                    let bo = self.bos.get(&req.handle).ok_or(XnuAdrenoError::InvalidBoHandle)?;
                    (bo.imported_ptr.map(|p| p as usize), bo.bytes)
                };
                if self.enforce_import_alias_class {
                    if let Some(a0) = imp_ptr {
                        let a1 = a0.saturating_add(imp_len);
                        let req_write = (req.permissions & crate::abi::map_perm::WRITE) != 0;
                        let conflict = self.bos.iter().any(|(&h, other)| {
                            if h == req.handle || other.iova.is_none() {
                                return false;
                            }
                            let Some(b0) = other.imported_ptr.map(|p| p as usize) else {
                                return false;
                            };
                            let b1 = b0.saturating_add(other.bytes);
                            let overlaps = a0 < b1 && b0 < a1;
                            let other_write =
                                (other.mapped_permissions & crate::abi::map_perm::WRITE) != 0;
                            overlaps && (other_write != req_write)
                        });
                        if conflict {
                            return Err(XnuAdrenoError::IoKitError {
                                method: method::BO_MAP,
                                status: 0xe000_02c2u32 as i32, // kIOReturnBadArgument
                            });
                        }
                    }
                }
                let require_uncached = req.reserved == crate::abi::map_flag::REQUIRE_UNCACHED;
                if req.reserved != 0 && !require_uncached {
                    return Err(XnuAdrenoError::IoKitError {
                        method: method::BO_MAP,
                        status: 0xe000_02c2u32 as i32, // kIOReturnBadArgument
                    });
                }
                if require_uncached {
                    if (self.params_flags & params_flags::IMPORT_UNCACHED_PROBE) == 0
                        || imp_ptr.is_none()
                        || (req.permissions & crate::abi::map_perm::WRITE) == 0
                        || req.writeback != 0
                        || req.shareability != crate::abi::map_perm::SHARE_OUTER
                    {
                        return Err(XnuAdrenoError::IoKitError {
                            method: method::BO_MAP,
                            status: 0xe000_02c2u32 as i32, // kIOReturnBadArgument
                        });
                    }
                    if !self.mock_import_is_uncached {
                        return Err(XnuAdrenoError::IoKitError {
                            method: method::BO_MAP,
                            status: 0xe000_02c7u32 as i32, // kIOReturnUnsupported
                        });
                    }
                }
                if (self.reject_rw_coherent_map || self.mock_import_is_uncached)
                    && imp_ptr.is_some()
                    && (req.permissions & crate::abi::map_perm::WRITE) != 0
                    && req.writeback != 0
                {
                    return Err(XnuAdrenoError::IoKitError {
                        method: method::BO_MAP,
                        status: 0xe000_02c2u32 as i32, // kIOReturnBadArgument
                    });
                }
                let bo = self.bos.get_mut(&req.handle).ok_or(XnuAdrenoError::InvalidBoHandle)?;
                let dev_flags = self
                    .device_flags_override
                    .unwrap_or(device_flags::CLIENT_IOVA | device_flags::CACHED_COHERENT);
                let assigned_iova = if let Some(preset) = bo.iova {
                    preset
                } else if (dev_flags & device_flags::CLIENT_IOVA) == 0 {
                    let va = self.next_kernel_iova;
                    self.next_kernel_iova += (bo.bytes as u64 + 0xffff) & !0xffff;
                    va
                } else {
                    req.iova
                };
                bo.iova = Some(assigned_iova);
                bo.mapped_permissions = req.permissions;
                self.last_mapped_permissions = Some(req.permissions);
                self.last_mapped_writeback = Some(req.writeback);
                self.last_mapped_shareability = Some(req.shareability);
                self.last_mapped_reserved = Some(req.reserved);
                let rep = NativeAdrenoAbiBoMapReply { iova: assigned_iova };
                let b = as_bytes(&rep);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            method::BO_CPU_MAP => {
                let mut req = NativeAdrenoAbiBoCpuMap::default();
                crate::abi::as_bytes_mut(&mut req).copy_from_slice(input);
                let bo = self.bos.get_mut(&req.handle).ok_or(XnuAdrenoError::InvalidBoHandle)?;
                if bo.imported_ptr.is_some() {
                    return Err(XnuAdrenoError::InvalidArgument("imported BO has no CPU map token"));
                }
                let tok = self.next_token;
                self.next_token += 1;
                bo.cpu_token = Some(tok);
                self.tokens.insert(tok, req.handle);
                let rep = NativeAdrenoAbiBoCpuMapReply {
                    token: tok,
                    reserved: 0,
                    bytes: bo.bytes as u64,
                };
                let b = as_bytes(&rep);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            method::BO_CPU_UNMAP => {
                let mut req = NativeAdrenoAbiBoCpuUnmap::default();
                crate::abi::as_bytes_mut(&mut req).copy_from_slice(input);
                self.tokens.remove(&req.token);
                if let Some(bo) = self.bos.get_mut(&req.handle) {
                    bo.cpu_token = None;
                }
                Ok(0)
            }
            method::BO_FREE => {
                let mut req = NativeAdrenoAbiBoFree::default();
                crate::abi::as_bytes_mut(&mut req).copy_from_slice(input);
                if let Some(rc) = self.mock_surface_refcount.get_mut(&req.handle) {
                    if *rc > 1 {
                        *rc -= 1;
                        return Ok(0);
                    }
                    self.mock_surface_refcount.remove(&req.handle);
                    self.mock_surface_handles.retain(|_, &mut h| h != req.handle);
                }
                if let Some(bo) = self.bos.remove(&req.handle) {
                    if let Some(tok) = bo.cpu_token {
                        self.tokens.remove(&tok);
                    }
                    Ok(0)
                } else {
                    Err(XnuAdrenoError::InvalidBoHandle)
                }
            }
            method::CREATE_QUEUE => {
                let q = self.next_queue;
                self.next_queue += 1;
                let rep = NativeAdrenoAbiQueueReply { queue: q };
                let b = as_bytes(&rep);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            method::CLOSE_QUEUE => Ok(0),
            method::SUBMIT => {
                let buffer_count: usize =
                    if input.len() == size_of::<NativeAdrenoAbiSubmit>() {
                        let mut req = NativeAdrenoAbiSubmit::default();
                        crate::abi::as_bytes_mut(&mut req).copy_from_slice(input);
                        if req.buffer_count == 0
                            || req.buffer_count as usize > crate::abi::NATIVE_ADRENO_ABI_MAX_BUFFERS
                        {
                            return Err(XnuAdrenoError::InvalidArgument(
                                "SUBMIT buffer_count out of range",
                            ));
                        }
                        let mut sub_bufs = Vec::with_capacity(req.buffer_count as usize);
                        for i in 0..req.buffer_count as usize {
                            let sb = req.buffers[i];
                            let bo = self.bos.get(&sb.handle).ok_or(XnuAdrenoError::InvalidBoHandle)?;
                            let mapped_iova = bo.iova.ok_or(XnuAdrenoError::InvalidBoHandle)?;
                            if sb.bytes == 0
                                || (sb.bytes & 3) != 0
                                || sb.iova < mapped_iova
                                || sb.iova - mapped_iova > bo.bytes as u64
                                || sb.bytes > (bo.bytes as u64) - (sb.iova - mapped_iova)
                            {
                                return Err(XnuAdrenoError::InvalidArgument("SUBMIT buffer out of BO range"));
                            }
                            self.submitted_words_total += (sb.bytes / 4) as usize;
                            sub_bufs.push(sb);
                        }
                        self.last_submitted_buffers = sub_bufs;
                        req.buffer_count as usize
                    } else if input.len() == size_of::<crate::abi::NativeAdrenoAbiSubmitScoped>() {
                        let mut req = crate::abi::NativeAdrenoAbiSubmitScoped::default();
                        crate::abi::as_bytes_mut(&mut req).copy_from_slice(input);
                        let scoped = (req.reserved & crate::abi::NATIVE_ADRENO_SUBMIT_SCOPED_IMPORTS) != 0;
                        let import_count = if scoped {
                            (req.reserved & crate::abi::NATIVE_ADRENO_SUBMIT_SCOPED_IMPORT_MASK) as usize
                        } else {
                            0
                        };
                        if req.buffer_count == 0
                            || req.buffer_count as usize + import_count
                                > crate::abi::NATIVE_ADRENO_ABI_SCOPED_MAX_BUFFERS
                        {
                            return Err(XnuAdrenoError::InvalidArgument(
                                "scoped SUBMIT counts out of range",
                            ));
                        }
                        for i in 0..req.buffer_count as usize {
                            let sb = req.buffers[i];
                            if !self.bos.contains_key(&sb.handle) {
                                return Err(XnuAdrenoError::InvalidBoHandle);
                            }
                            self.submitted_words_total += (sb.bytes / 4) as usize;
                        }
                        self.last_scoped_submit_imports.clear();
                        for i in 0..import_count {
                            let sb = req.buffers[req.buffer_count as usize + i];
                            if sb.iova != 0 || (sb.bytes != 1 && sb.bytes != 3) {
                                return Err(XnuAdrenoError::InvalidArgument(
                                    "invalid scoped import entry",
                                ));
                            }
                            if !self.bos.contains_key(&sb.handle) {
                                return Err(XnuAdrenoError::InvalidBoHandle);
                            }
                            self.last_scoped_submit_imports.push((sb.handle, sb.bytes));
                        }
                        req.buffer_count as usize
                    } else {
                        return Err(XnuAdrenoError::AbiMismatch("bad SUBMIT size"));
                    };
                self.submitted_ib_count += buffer_count;
                let f = self.next_fence;
                self.next_fence += 1;
                self.timestamp_ticks += 1000;
                {
                    let f32v = f as u32;
                    let flags = self.status_page_box.flags;
                    let fe = self.status_page_box.fault_epoch;
                    let su = self.status_page_box.suspends;
                    if self.auto_retire_status_page {
                        self.publish_mock_status_page(flags, f32v, f32v, [f32v, 0], fe, su);
                    } else {
                        let gr = self.status_page_box.global_retired;
                        let rr = self.status_page_box.ring_retired;
                        self.publish_mock_status_page(flags, f32v, gr, rr, fe, su);
                    }
                }
                let rep = NativeAdrenoAbiSubmitReply { fence: f };
                let b = as_bytes(&rep);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            method::SUBMIT_MANIFEST => {
                if input.len() != size_of::<NativeAdrenoAbiSubmitManifest>() {
                    return Err(XnuAdrenoError::AbiMismatch("bad SUBMIT_MANIFEST size"));
                }
                let mut req = NativeAdrenoAbiSubmitManifest::default();
                crate::abi::as_bytes_mut(&mut req).copy_from_slice(input);
                if req.base.buffer_count == 0
                    || req.base.buffer_count as usize > crate::abi::NATIVE_ADRENO_ABI_MAX_BUFFERS
                    || req.base.reserved != 0
                    || (req.manifest_flags & !manifest_flags::KNOWN_MASK) != 0
                {
                    return Err(XnuAdrenoError::InvalidArgument("invalid SUBMIT_MANIFEST header"));
                }
                let has_cpu_tags = (req.manifest_flags & manifest_flags::HAS_CPU_TAGS) != 0;
                let max_entries = if has_cpu_tags {
                    NATIVE_ADRENO_ABI_MAX_MANIFEST_ACCESSES
                } else {
                    NATIVE_ADRENO_ABI_MAX_MANIFEST_LEGACY_ACCESSES
                };
                if req.access_count as usize > max_entries {
                    return Err(XnuAdrenoError::InvalidArgument(
                        "SUBMIT_MANIFEST access_count out of range",
                    ));
                }
                let mut sub_bufs = Vec::with_capacity(req.base.buffer_count as usize);
                for i in 0..req.base.buffer_count as usize {
                    let sb = req.base.buffers[i];
                    let bo = self.bos.get(&sb.handle).ok_or(XnuAdrenoError::InvalidBoHandle)?;
                    let mapped_iova = bo.iova.ok_or(XnuAdrenoError::InvalidBoHandle)?;
                    if sb.bytes == 0
                        || (sb.bytes & 3) != 0
                        || sb.iova < mapped_iova
                        || sb.iova - mapped_iova > bo.bytes as u64
                        || sb.bytes > (bo.bytes as u64) - (sb.iova - mapped_iova)
                    {
                        return Err(XnuAdrenoError::InvalidArgument("SUBMIT_MANIFEST buffer out of BO range"));
                    }
                    self.submitted_words_total += (sb.bytes / 4) as usize;
                    sub_bufs.push(sb);
                }
                self.last_submitted_buffers = sub_bufs;
                let mut parsed_accesses = Vec::with_capacity(req.access_count as usize);
                let raw_access_bytes = unsafe {
                    core::slice::from_raw_parts(
                        req.accesses.as_ptr().cast::<u8>(),
                        size_of::<NativeAdrenoAbiSubmitAccessLegacy>()
                            * NATIVE_ADRENO_ABI_MAX_MANIFEST_LEGACY_ACCESSES,
                    )
                };
                for i in 0..req.access_count as usize {
                    let (handle, offset_pages, pages_and_flags, cpu_tag) = if has_cpu_tags {
                        let a = req.accesses[i];
                        (a.handle, a.offset_pages, a.pages_and_flags, a.cpu_tag)
                    } else {
                        let mut leg = NativeAdrenoAbiSubmitAccessLegacy::default();
                        let off = i * size_of::<NativeAdrenoAbiSubmitAccessLegacy>();
                        crate::abi::as_bytes_mut(&mut leg).copy_from_slice(
                            &raw_access_bytes[off..off + size_of::<NativeAdrenoAbiSubmitAccessLegacy>()],
                        );
                        (leg.handle, leg.offset_pages, leg.pages_and_flags, 0u64)
                    };
                    let pages = pages_and_flags & access_flags::PAGE_COUNT_MASK;
                    let acc = (pages_and_flags >> 30) & 3u32;
                    let bo = self.bos.get(&handle).ok_or(XnuAdrenoError::InvalidBoHandle)?;
                    let off_bytes = (offset_pages as u64) << 12;
                    let len_bytes = (pages as u64) << 12;
                    if pages == 0
                        || acc == 0
                        || off_bytes > bo.bytes as u64
                        || len_bytes > (bo.bytes as u64).saturating_sub(off_bytes)
                    {
                        return Err(XnuAdrenoError::InvalidArgument(
                            "SUBMIT_MANIFEST access out of BO bounds",
                        ));
                    }
                    parsed_accesses.push((handle, offset_pages, pages_and_flags, cpu_tag));
                }
                self.manifest_submit_calls += 1;
                self.last_manifest_flags = req.manifest_flags;
                self.last_manifest_accesses = parsed_accesses;
                self.submitted_ib_count += req.base.buffer_count as usize;
                let f = self.next_fence;
                self.next_fence += 1;
                self.timestamp_ticks += 1000;
                {
                    let f32v = f as u32;
                    let flags = self.status_page_box.flags;
                    let fe = self.status_page_box.fault_epoch;
                    let su = self.status_page_box.suspends;
                    if self.auto_retire_status_page {
                        self.publish_mock_status_page(flags, f32v, f32v, [f32v, 0], fe, su);
                    } else {
                        let gr = self.status_page_box.global_retired;
                        let rr = self.status_page_box.ring_retired;
                        self.publish_mock_status_page(flags, f32v, gr, rr, fe, su);
                    }
                }
                let rep = NativeAdrenoAbiSubmitReply { fence: f };
                let b = as_bytes(&rep);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            method::SUBMIT_MANIFEST_FLEX => {
                // The kernel refuses a method it does not know with kIOReturnUnsupported.
                const K_IORETURN_UNSUPPORTED: i32 = 0xe000_02c7u32 as i32;
                const K_IORETURN_BAD_ARGUMENT: i32 = 0xe000_02c2u32 as i32;
                if (self.params_flags & params_flags::SUBMIT_MANIFEST_FLEX) == 0 {
                    return Err(XnuAdrenoError::IoKitError {
                        method: abi_method,
                        status: K_IORETURN_UNSUPPORTED,
                    });
                }
                self.manifest_flex_attempts += 1;
                if self.reject_manifest_flex {
                    return Err(XnuAdrenoError::IoKitError {
                        method: abi_method,
                        status: K_IORETURN_UNSUPPORTED,
                    });
                }
                let bad = Err(XnuAdrenoError::IoKitError {
                    method: abi_method,
                    status: K_IORETURN_BAD_ARGUMENT,
                });
                let hdr_len = size_of::<NativeAdrenoAbiSubmitManifestFlexHdr>();
                if input.len() < hdr_len || input.len() > NATIVE_ADRENO_ABI_MAX_MANIFEST_FLEX_WIRE_BYTES {
                    return bad;
                }
                let mut hdr = NativeAdrenoAbiSubmitManifestFlexHdr::default();
                crate::abi::as_bytes_mut(&mut hdr).copy_from_slice(&input[..hdr_len]);
                let (n_ib, n_acc) = (hdr.buffer_count as usize, hdr.access_count as usize);
                if n_ib == 0
                    || n_ib > NATIVE_ADRENO_ABI_MAX_MANIFEST_FLEX_BUFFERS
                    || n_acc > NATIVE_ADRENO_ABI_MAX_MANIFEST_FLEX_ACCESSES
                    || n_ib + n_acc > NATIVE_ADRENO_ABI_MAX_MANIFEST_FLEX_ENTRIES
                    || hdr.reserved != 0
                    || (hdr.manifest_flags & !manifest_flags::KNOWN_MASK) != 0
                    || input.len() != hdr_len + 24 * (n_ib + n_acc)
                {
                    return bad;
                }
                let mut sub_bufs = Vec::with_capacity(n_ib);
                for i in 0..n_ib {
                    let mut sb = crate::abi::NativeAdrenoAbiSubmitBuffer::default();
                    let off = hdr_len + 24 * i;
                    crate::abi::as_bytes_mut(&mut sb).copy_from_slice(&input[off..off + 24]);
                    let bo = self.bos.get(&sb.handle).ok_or(XnuAdrenoError::InvalidBoHandle)?;
                    let mapped_iova = bo.iova.ok_or(XnuAdrenoError::InvalidBoHandle)?;
                    if sb.bytes == 0
                        || (sb.bytes & 3) != 0
                        || sb.iova < mapped_iova
                        || sb.iova - mapped_iova > bo.bytes as u64
                        || sb.bytes > (bo.bytes as u64) - (sb.iova - mapped_iova)
                    {
                        return bad;
                    }
                    self.submitted_words_total += (sb.bytes / 4) as usize;
                    sub_bufs.push(sb);
                }
                let has_cpu_tags = (hdr.manifest_flags & manifest_flags::HAS_CPU_TAGS) != 0;
                let mut parsed_accesses = Vec::with_capacity(n_acc);
                for i in 0..n_acc {
                    let mut a = crate::abi::NativeAdrenoAbiSubmitAccess::default();
                    let off = hdr_len + 24 * (n_ib + i);
                    crate::abi::as_bytes_mut(&mut a).copy_from_slice(&input[off..off + 24]);
                    let pages = a.pages_and_flags & access_flags::PAGE_COUNT_MASK;
                    let acc = (a.pages_and_flags >> 30) & 3u32;
                    let bo = self.bos.get(&a.handle).ok_or(XnuAdrenoError::InvalidBoHandle)?;
                    let off_bytes = (a.offset_pages as u64) << 12;
                    let len_bytes = (pages as u64) << 12;
                    if pages == 0
                        || acc == 0
                        || off_bytes > bo.bytes as u64
                        || len_bytes > (bo.bytes as u64).saturating_sub(off_bytes)
                    {
                        return bad;
                    }
                    let cpu_tag = if has_cpu_tags { a.cpu_tag } else { 0 };
                    parsed_accesses.push((a.handle, a.offset_pages, a.pages_and_flags, cpu_tag));
                }
                self.last_submitted_buffers = sub_bufs;
                self.manifest_flex_submit_calls += 1;
                self.last_flex_wire_bytes = input.len();
                self.last_manifest_flags = hdr.manifest_flags;
                self.last_manifest_accesses = parsed_accesses;
                self.submitted_ib_count += n_ib;
                let f = self.next_fence;
                self.next_fence += 1;
                self.timestamp_ticks += 1000;
                {
                    let f32v = f as u32;
                    let flags = self.status_page_box.flags;
                    let fe = self.status_page_box.fault_epoch;
                    let su = self.status_page_box.suspends;
                    if self.auto_retire_status_page {
                        self.publish_mock_status_page(flags, f32v, f32v, [f32v, 0], fe, su);
                    } else {
                        let gr = self.status_page_box.global_retired;
                        let rr = self.status_page_box.ring_retired;
                        self.publish_mock_status_page(flags, f32v, gr, rr, fe, su);
                    }
                }
                let rep = NativeAdrenoAbiSubmitReply { fence: f };
                let b = as_bytes(&rep);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            method::GET_SURFACE_GEN => {
                if input.len() != size_of::<NativeAdrenoAbiSurfaceGenQuery>() {
                    return Err(XnuAdrenoError::AbiMismatch("bad GET_SURFACE_GEN size"));
                }
                let mut req = NativeAdrenoAbiSurfaceGenQuery::default();
                crate::abi::as_bytes_mut(&mut req).copy_from_slice(input);
                if !self.bos.contains_key(&req.handle) {
                    return Err(XnuAdrenoError::InvalidBoHandle);
                }
                let rep = NativeAdrenoAbiSurfaceGenReply { surface_gen: 1 };
                let b = as_bytes(&rep);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            method::WAIT_FENCE => {
                self.wait_fence_calls += 1;
                let mut req = NativeAdrenoAbiWaitFence::default();
                crate::abi::as_bytes_mut(&mut req).copy_from_slice(input);
                if req.fence >= self.next_fence {
                    return Err(XnuAdrenoError::InvalidArgument("unknown future fence"));
                }
                Ok(0)
            }
            method::GET_TIMESTAMP => {
                self.timestamp_ticks += 100;
                let rep = NativeAdrenoAbiTimestamp {
                    ticks: self.timestamp_ticks,
                };
                let b = as_bytes(&rep);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            method::GET_STATUS => {
                self.get_status_calls += 1;
                let rep = NativeAdrenoAbiStatus {
                    faults: self.faults,
                    suspends: self.suspends,
                };
                let b = as_bytes(&rep);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            method::SET_PRIORITY => {
                let fg = u32::from_le_bytes(input[0..4].try_into().unwrap());
                let bg = u32::from_le_bytes(input[4..8].try_into().unwrap());
                if fg == 3 || fg > 5 || bg > 5 {
                    return Err(XnuAdrenoError::InvalidArgument("invalid GPU priority"));
                }
                self.last_priority = Some((fg, bg));
                Ok(0)
            }
            x if x == NATIVE_ADRENO_HANDOFF_BASE + NGP_METHOD_MODE => {
                let mode = NgpMode {
                    version: NGP_VERSION,
                    format: NGP_BGRX8888,
                    width: u64::from(GOP_SCANOUT_WIDTH),
                    height: u64::from(GOP_SCANOUT_HEIGHT),
                    stride: u64::from(GOP_SCANOUT_STRIDE_BYTES),
                    bytes: u64::from(GOP_SCANOUT_TOTAL_BYTES),
                };
                let b = as_bytes(&mode);
                output[..b.len()].copy_from_slice(b);
                Ok(b.len())
            }
            _ => Err(XnuAdrenoError::UnsupportedMethod(abi_method)),
        }
    }

    fn map_cpu_view(&mut self, token: u32) -> Result<(*mut u8, usize), XnuAdrenoError> {
        if self.fail_map_cpu_view {
            return Err(XnuAdrenoError::IoKitError {
                method: method::BO_CPU_MAP,
                status: -536_870_212,
            });
        }
        let &handle = self.tokens.get(&token).ok_or(XnuAdrenoError::InvalidBoHandle)?;
        let bo = self.bos.get_mut(&handle).ok_or(XnuAdrenoError::InvalidBoHandle)?;
        Ok((bo.backing.as_mut_ptr(), bo.bytes))
    }

    fn unmap_cpu_view(&mut self, _token: u32, _addr: *mut u8) -> Result<(), XnuAdrenoError> {
        Ok(())
    }

    fn map_status_page(&mut self) -> Option<*const NativeAdrenoSharedStatus> {
        if (self.params_flags & params_flags::STATUS_PAGE) != 0 {
            Some(&*self.status_page_box as *const NativeAdrenoSharedStatus)
        } else {
            None
        }
    }

    fn try_import_iosurface(
        &mut self,
        iosurface_id: u32,
        surface_offset_from_page: u32,
        host_addr: u64,
        bytes: u64,
    ) -> Result<Option<(u64, u64)>, XnuAdrenoError> {
        if !self.mock_redwood_surface_mode || iosurface_id == 0 {
            return Ok(None);
        }
        self.redwood_surface_import_calls += 1;
        if let Some(&handle) = self.mock_surface_handles.get(&iosurface_id) {
            let eff_iova = self
                .bos
                .get(&handle)
                .and_then(|b| b.iova)
                .ok_or(XnuAdrenoError::InvalidBoHandle)?;
            *self.mock_surface_refcount.entry(handle).or_insert(0) += 1;
            return Ok(Some((handle, eff_iova)));
        }
        let base_iova = self.next_kernel_iova;
        let Some(eff_iova) = compute_redwood_surface_iova(
            base_iova,
            self.mock_redwood_surf_offset,
            surface_offset_from_page,
        ) else {
            return Ok(None);
        };
        let aligned_bytes = (bytes.max(4096) + 4095) & !4095;
        self.next_kernel_iova += (aligned_bytes + 0xffff) & !0xffff;
        let h = self.next_handle;
        self.next_handle += 1;
        self.bos.insert(
            h,
            MockKernelBo {
                bytes: aligned_bytes as usize,
                iova: Some(eff_iova),
                imported_ptr: Some(host_addr as *mut u8),
                mapped_permissions: 0,
                backing: Vec::new(),
                cpu_token: None,
            },
        );
        self.mock_surface_handles.insert(iosurface_id, h);
        self.mock_surface_refcount.insert(h, 1);
        Ok(Some((h, eff_iova)))
    }

    fn imported_ro_is_coherent(&self) -> bool {
        self.imported_ro_coherent
    }
}
