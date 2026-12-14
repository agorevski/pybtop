use crate::model::Gpu;
use std::ffi::{c_char, c_int, c_void, CStr};

type Device = *mut c_void;
type Status = c_int;
type Lifecycle = unsafe extern "C" fn() -> Status;
type Count = unsafe extern "C" fn(*mut u32) -> Status;
type Handle = unsafe extern "C" fn(u32, *mut Device) -> Status;
type Name = unsafe extern "C" fn(Device, *mut c_char, u32) -> Status;
type Temperature = unsafe extern "C" fn(Device, u32, *mut u32) -> Status;
type Metric<T> = unsafe extern "C" fn(Device, *mut T) -> Status;

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
#[derive(Default)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}

struct Library(*mut c_void);

impl Drop for Library {
    fn drop(&mut self) {
        unsafe { libc::dlclose(self.0) };
    }
}

struct Nvml {
    _library: Library,
    shutdown: Lifecycle,
    count: Count,
    handle: Handle,
    name: Option<Name>,
    utilization: Option<Metric<Utilization>>,
    memory: Option<Metric<Memory>>,
    temperature: Option<Temperature>,
    power: Option<Metric<u32>>,
}

impl Nvml {
    fn load() -> Option<Self> {
        let library = [c"libnvidia-ml.so.1", c"libnvidia-ml.so"]
            .into_iter()
            .find_map(|name| {
                let ptr = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
                (!ptr.is_null()).then(|| Library(ptr))
            })?;

        // Each signature matches the named NVML ABI. A null symbol maps to None;
        // keeping the library in Nvml keeps the function pointers valid through shutdown.
        macro_rules! symbol {
            ($name:literal, $ty:ty) => {
                unsafe {
                    std::mem::transmute::<*mut c_void, Option<$ty>>(libc::dlsym(
                        library.0,
                        $name.as_ptr(),
                    ))
                }
            };
        }
        let init = symbol!(c"nvmlInit_v2", Lifecycle)?;
        let shutdown = symbol!(c"nvmlShutdown", Lifecycle)?;
        let count = symbol!(c"nvmlDeviceGetCount_v2", Count)?;
        let handle = symbol!(c"nvmlDeviceGetHandleByIndex_v2", Handle)?;
        if unsafe { init() } != 0 {
            return None;
        }
        Some(Self {
            shutdown,
            count,
            handle,
            name: symbol!(c"nvmlDeviceGetName", Name),
            utilization: symbol!(c"nvmlDeviceGetUtilizationRates", Metric<Utilization>),
            memory: symbol!(c"nvmlDeviceGetMemoryInfo", Metric<Memory>),
            temperature: symbol!(c"nvmlDeviceGetTemperature", Temperature),
            power: symbol!(c"nvmlDeviceGetPowerUsage", Metric<u32>),
            _library: library,
        })
    }

    fn device(&self, index: u32) -> Option<Gpu> {
        // Only use a live NVML handle and bounded, ABI-sized output buffers.
        unsafe {
            let dev = query(|out| (self.handle)(index, out)).filter(|p| !p.is_null())?;
            let name = self.name.and_then(|get| {
                let mut buf = [0u8; 96];
                if get(dev, buf.as_mut_ptr().cast(), buf.len() as u32) != 0 {
                    return None;
                }
                let mut name = CStr::from_bytes_until_nul(&buf)
                    .ok()?
                    .to_string_lossy()
                    .into_owned();
                name.retain(|ch| !ch.is_control());
                (!name.trim().is_empty()).then(|| name.trim().to_owned())
            });
            let mem = self
                .memory
                .and_then(|get| query(|out| get(dev, out)))
                .unwrap_or_default();
            Some(Gpu {
                name: name.unwrap_or_else(|| format!("GPU {index}")),
                utilization: self
                    .utilization
                    .and_then(|get| query(|out| get(dev, out)))
                    .map(|u| u.gpu),
                temp_c: self
                    .temperature
                    .and_then(|get| query(|out| get(dev, 0, out))),
                mem_used: mem.used,
                mem_total: mem.total,
                power_w: self
                    .power
                    .and_then(|get| query(|out| get(dev, out)))
                    .map(|mw| f64::from(mw) / 1000.0),
            })
        }
    }
}

fn query<T: Default>(get: impl FnOnce(*mut T) -> Status) -> Option<T> {
    let mut value = T::default();
    (get(&mut value) == 0).then_some(value)
}

impl Drop for Nvml {
    fn drop(&mut self) {
        unsafe { (self.shutdown)() };
    }
}

pub struct GpuSampler(Option<Nvml>);

impl Default for GpuSampler {
    fn default() -> Self {
        Self(Nvml::load())
    }
}

impl GpuSampler {
    pub fn sample(&mut self) -> Vec<Gpu> {
        let Some(nvml) = &self.0 else {
            return Vec::new();
        };
        let count = query(|out| unsafe { (nvml.count)(out) }).unwrap_or_default();
        (0..count).filter_map(|i| nvml.device(i)).collect()
    }
}
