// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Use, memory and temperature of the graphics card. AMD tells it in files of the kernel, NVIDIA
//! only through its library NVML, which comes with the driver. Others do not tell it.

use std::ffi::{CString, c_char, c_int, c_uint, c_ulonglong, c_void};
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use libloading::Library;

const CARDS: &str = "/sys/class/drm";

/// What the card does not tell is missing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    /// From 0 to 1.
    pub load: Option<f32>,
    /// Used and all memory in bytes.
    pub memory: Option<(f32, f32)>,
    /// In degrees Celsius.
    pub heat: Option<f32>,
}

pub struct Gpu {
    /// Of the kernel, such as `/sys/class/drm/card1/device`.
    device: PathBuf,
    nvidia: Option<Card>,
}

impl Gpu {
    /// The card with the most memory, because the one in the processor is seldom meant.
    pub fn find() -> Option<Self> {
        let entries = fs::read_dir(CARDS).ok()?.flatten();
        let names = entries.map(|entry| entry.file_name().to_string_lossy().into_owned());
        // `card1-DP-1` is a monitor.
        let mut cards: Vec<String> = names
            .filter(|name| {
                let number = name.strip_prefix("card").unwrap_or_default();
                !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
            })
            .collect();
        cards.sort();
        let mut best: Option<(f32, Self)> = None;
        for card in cards {
            let device = Path::new(CARDS).join(card).join("device");
            let Some(gpu) = Self::open(device) else {
                continue;
            };
            let memory = gpu.read().memory.map_or(0.0, |(_, all)| all);
            if best.as_ref().is_none_or(|(most, _)| memory > *most) {
                best = Some((memory, gpu));
            }
        }
        best.map(|(_, gpu)| gpu)
    }

    fn open(device: PathBuf) -> Option<Self> {
        if device.join("gpu_busy_percent").exists() {
            return Some(Self {
                device,
                nvidia: None,
            });
        }
        let driver = fs::read_link(device.join("driver")).ok()?;
        if driver.file_name()? != "nvidia" || sleeps(&device) {
            return None;
        }
        let address = fs::canonicalize(&device).ok()?;
        let nvidia = Card::open(address.file_name()?.to_str()?)?;
        Some(Self {
            device,
            nvidia: Some(nvidia),
        })
    }

    pub fn read(&self) -> Reading {
        // A question would wake it up, and that costs a laptop much of its battery.
        if sleeps(&self.device) {
            return Reading::default();
        }
        match &self.nvidia {
            Some(card) => card.read(),
            None => read_files(&self.device),
        }
    }
}

fn sleeps(device: &Path) -> bool {
    let state = fs::read_to_string(device.join("power/runtime_status"));
    state.is_ok_and(|state| state.trim() == "suspended")
}

fn read_files(device: &Path) -> Reading {
    let number = |path: PathBuf| fs::read_to_string(path).ok()?.trim().parse::<f32>().ok();
    let used = number(device.join("mem_info_vram_used"));
    let all = number(device.join("mem_info_vram_total")).filter(|all| *all > 0.0);
    let sensors = fs::read_dir(device.join("hwmon")).into_iter().flatten();
    let mut heat = sensors
        .flatten()
        .filter_map(|sensor| number(sensor.path().join("temp1_input")));
    Reading {
        load: number(device.join("gpu_busy_percent")).map(|percent| percent / 100.0),
        memory: used.zip(all),
        heat: heat.next().map(|heat| heat / 1000.0),
    }
}

type Handle = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct Load {
    gpu: c_uint,
    memory: c_uint,
}

#[repr(C)]
#[derive(Default)]
struct Memory {
    all: c_ulonglong,
    free: c_ulonglong,
    used: c_ulonglong,
}

/// Newer drivers tell what they keep for themselves, and the older question counts that as used.
#[repr(C)]
#[derive(Default)]
struct Memory2 {
    version: c_uint,
    all: c_ulonglong,
    reserved: c_ulonglong,
    free: c_ulonglong,
    used: c_ulonglong,
}

/// The size of the struct, and its version in the highest byte.
const MEMORY_2: c_uint = size_of::<Memory2>() as c_uint | 2 << 24;

/// The functions of NVML that are needed. 0 means that one worked.
struct Nvml {
    stop: unsafe extern "C" fn() -> c_int,
    find: unsafe extern "C" fn(*const c_char, *mut Handle) -> c_int,
    load: unsafe extern "C" fn(Handle, *mut Load) -> c_int,
    memory: unsafe extern "C" fn(Handle, *mut Memory) -> c_int,
    memory_2: Option<unsafe extern "C" fn(Handle, *mut Memory2) -> c_int>,
    heat: unsafe extern "C" fn(Handle, c_int, *mut c_uint) -> c_int,
    /// Last, so it is closed after everything else.
    _library: Library,
}

/// All items share one, and it is closed with the last of them.
static NVML: Mutex<Weak<Nvml>> = Mutex::new(Weak::new());

impl Nvml {
    fn get() -> Option<Arc<Self>> {
        let mut shared = NVML.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(nvml) = shared.upgrade() {
            return Some(nvml);
        }
        let nvml = Arc::new(Self::start()?);
        *shared = Arc::downgrade(&nvml);
        Some(nvml)
    }

    fn start() -> Option<Self> {
        // SAFETY: this is the library of the driver, and the types are those of its `nvml.h`. The
        // functions are only used while the library is open, because they are in one struct.
        unsafe {
            let library = Library::new("libnvidia-ml.so.1").ok()?;
            let start: unsafe extern "C" fn() -> c_int = *library.get(b"nvmlInit_v2\0").ok()?;
            let stop: unsafe extern "C" fn() -> c_int = *library.get(b"nvmlShutdown\0").ok()?;
            if start() != 0 {
                return None;
            }
            Some(Self {
                stop,
                find: *library.get(b"nvmlDeviceGetHandleByPciBusId_v2\0").ok()?,
                load: *library.get(b"nvmlDeviceGetUtilizationRates\0").ok()?,
                memory: *library.get(b"nvmlDeviceGetMemoryInfo\0").ok()?,
                memory_2: library
                    .get(b"nvmlDeviceGetMemoryInfo_v2\0")
                    .ok()
                    .map(|function| *function),
                heat: *library.get(b"nvmlDeviceGetTemperature\0").ok()?,
                _library: library,
            })
        }
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: it was started, and the last card that used it is gone.
        unsafe { (self.stop)() };
    }
}

struct Card {
    nvml: Arc<Nvml>,
    handle: Handle,
}

// SAFETY: NVML may be called from every thread, and its handles stay valid until it is stopped.
unsafe impl Send for Card {}

impl Card {
    /// `address` is the one on the bus, such as `0000:01:00.0`.
    fn open(address: &str) -> Option<Self> {
        let address = CString::new(address).ok()?;
        let nvml = Nvml::get()?;
        let mut handle = ptr::null_mut();
        // SAFETY: both pointers are valid during the call.
        let answer = unsafe { (nvml.find)(address.as_ptr(), &mut handle) };
        (answer == 0).then_some(Self { nvml, handle })
    }

    fn read(&self) -> Reading {
        let (mut load, mut heat) = (Load::default(), 0);
        // SAFETY: the handle is from this library, and all pointers are valid during the calls.
        let (has_load, has_heat) = unsafe {
            (
                (self.nvml.load)(self.handle, &mut load) == 0,
                // 0 is the sensor of the chip.
                (self.nvml.heat)(self.handle, 0, &mut heat) == 0,
            )
        };
        Reading {
            load: has_load.then(|| (load.gpu as f32 / 100.0).min(1.0)),
            memory: self
                .memory()
                .filter(|(_, all)| *all > 0)
                .map(|(used, all)| (used as f32, all as f32)),
            heat: has_heat.then_some(heat as f32),
        }
    }

    /// Used and all.
    fn memory(&self) -> Option<(c_ulonglong, c_ulonglong)> {
        if let Some(ask) = self.nvml.memory_2 {
            let mut memory = Memory2 {
                version: MEMORY_2,
                ..Memory2::default()
            };
            // SAFETY: as above, and the version says which struct this is.
            if unsafe { ask(self.handle, &mut memory) } == 0 {
                return Some((memory.used, memory.all));
            }
        }
        let mut memory = Memory::default();
        // SAFETY: as above.
        let answer = unsafe { (self.nvml.memory)(self.handle, &mut memory) };
        (answer == 0).then_some((memory.used, memory.all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_of_the_kernel() {
        let folder = std::env::temp_dir().join(format!("usrdeck-gpu-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("hwmon/hwmon3")).unwrap();
        fs::create_dir_all(folder.join("power")).unwrap();
        let write = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
        assert!(Gpu::open(folder.clone()).is_none());
        write("gpu_busy_percent", "42\n");
        let gpu = Gpu::open(folder.clone()).unwrap();
        let expected = Reading {
            load: Some(0.42),
            ..Reading::default()
        };
        assert_eq!(gpu.read(), expected);
        write("mem_info_vram_used", "1000\n");
        write("mem_info_vram_total", "4000\n");
        write("hwmon/hwmon3/temp1_input", "61000\n");
        write("power/runtime_status", "active\n");
        let expected = Reading {
            memory: Some((1000.0, 4000.0)),
            heat: Some(61.0),
            ..expected
        };
        assert_eq!(gpu.read(), expected);
        write("power/runtime_status", "suspended\n");
        assert_eq!(gpu.read(), Reading::default());
        fs::remove_dir_all(&folder).unwrap();
    }

    /// `cargo test -p usrdeck-builtin card_of_this -- --ignored --nocapture`
    #[test]
    #[ignore = "depends on the computer"]
    fn card_of_this_computer() {
        let start = std::time::Instant::now();
        let gpu = Gpu::find();
        println!("found in {:?}: {}", start.elapsed(), gpu.is_some());
        let Some(gpu) = gpu else { return };
        for _ in 0..5 {
            let start = std::time::Instant::now();
            let reading = gpu.read();
            println!("{reading:?} in {:?}", start.elapsed());
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
}
