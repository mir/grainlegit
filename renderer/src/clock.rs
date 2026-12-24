//! Asks Adreno GPUs to hold their top clock while a slider moves.
//!
//! Drawing for a slider comes in bursts of a few milliseconds. The GPU's governor sees it mostly
//! idle and lowers the clock, which makes each burst take up to twice as long. wgpu has no API
//! for VK_QCOM_queue_perf_hint, so this opens the Vulkan device with the extension added.

use ash::vk;
use std::cell::Cell;
use std::ffi::{c_void, CStr};
use wgpu::hal::api::Vulkan;

const EXTENSION: &CStr = c"VK_QCOM_queue_perf_hint";
// From vulkan_core.h; ash 0.38 predates the extension.
const INFO: i32 = 1000302000;
const FEATURES: i32 = 1000302001;
const DEFAULT: i32 = 0;
const FREQUENCY_MAX: i32 = 2;

#[repr(C)]
struct PerfHintInfo {
    ty: vk::StructureType,
    next: *const c_void,
    hint: i32,
    scale: u32,
}

#[repr(C)]
struct PerfHintFeatures {
    ty: vk::StructureType,
    next: *mut c_void,
    supported: vk::Bool32,
}

type SetPerfHint = unsafe extern "system" fn(vk::Queue, *const PerfHintInfo) -> vk::Result;

pub struct Clock {
    set: SetPerfHint,
    queue: vk::Queue,
    raised: Cell<bool>,
}

impl Clock {
    /// Holds the top clock until it is lowered again. Call it on the thread that submits work,
    /// because Vulkan requires exclusive access to the queue.
    pub fn raise(&self, raised: bool) {
        if self.raised.replace(raised) != raised {
            let info = PerfHintInfo {
                ty: vk::StructureType::from_raw(INFO),
                next: std::ptr::null(),
                hint: if raised { FREQUENCY_MAX } else { DEFAULT },
                scale: 0,
            };
            // The hint only affects speed, so a failure is harmless.
            let _ = unsafe { (self.set)(self.queue, &info) };
        }
    }
}

/// Opens the device with the clock control, or returns None if the GPU does not support it.
pub fn open_device(
    adapter: &wgpu::Adapter,
    descriptor: &wgpu::DeviceDescriptor,
) -> Option<(wgpu::Device, wgpu::Queue, Clock)> {
    // Every handle comes from this adapter, and the features struct outlives device creation.
    unsafe {
        let hal = adapter.as_hal::<Vulkan>()?;
        if !hal
            .physical_device_capabilities()
            .supports_extension(EXTENSION)
        {
            return None;
        }
        let instance = hal.shared_instance().raw_instance();
        let mut features = PerfHintFeatures {
            ty: vk::StructureType::from_raw(FEATURES),
            next: std::ptr::null_mut(),
            supported: vk::FALSE,
        };
        let mut query = vk::PhysicalDeviceFeatures2 {
            p_next: (&raw mut features).cast(),
            ..Default::default()
        };
        instance.get_physical_device_features2(hal.raw_physical_device(), &mut query);
        if features.supported == vk::FALSE {
            return None;
        }
        features.next = std::ptr::null_mut();
        let features = &raw mut features;
        let open = hal
            .open_with_callback(
                descriptor.required_features,
                &descriptor.required_limits,
                &descriptor.memory_hints,
                Some(Box::new(move |args| {
                    args.extensions.push(EXTENSION);
                    (*features).next = args.create_info.p_next.cast_mut();
                    args.create_info.p_next = features.cast();
                })),
            )
            .ok()?;
        let queue = open.device.raw_queue();
        let name = c"vkQueueSetPerfHintQCOM".as_ptr();
        let set = instance.get_device_proc_addr(open.device.raw_device().handle(), name)?;
        let clock = Clock {
            set: std::mem::transmute::<unsafe extern "system" fn(), SetPerfHint>(set),
            queue,
            raised: Cell::new(false),
        };
        drop(hal);
        let (device, queue) = adapter
            .create_device_from_hal::<Vulkan>(open, descriptor)
            .ok()?;
        Some((device, queue, clock))
    }
}
