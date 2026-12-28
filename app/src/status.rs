//! How busy the PC is: the numbers and curves for the controls' status page.
use crate::words::t;
use crate::say;
use std::{collections::HashMap, ffi::c_void, sync::{Arc, Mutex}, thread::sleep, time::{Duration, Instant}};
use windows::{
    Win32::{
        Foundation::{FILETIME, HMODULE},
        NetworkManagement::{IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2}, Ndis::IfOperStatusUp},
        System::{
            LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
            Performance::*,
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
        },
    },
    core::{PCSTR, s, w},
};

/// The saved switch; off until the user turns it on.
pub const ON: &str = "status-page";
/// A curve shows this many seconds.
pub const SECONDS: usize = 60;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Load {
    /// Shares from 0 to 1, the latest last.
    cpu: Vec<f32>,
    gpu: Vec<f32>,
    memory: Vec<f32>,
    /// Bits per second, both ways.
    network: Vec<f32>,
    down: f64,
    up: f64,
    /// Bytes in use and in all.
    bytes: (u64, u64),
    /// Of an NVIDIA card, in °C.
    heat: Option<u32>,
    /// Percent, and whether it charges or is plugged in.
    battery: Option<(u8, bool)>,
}

pub struct Card {
    pub name: &'static str,
    pub value: String,
    pub about: String,
    pub curve: Vec<f32>,
}

impl Load {
    /// What to show; what this PC doesn't tell is left out.
    pub fn cards(&self) -> Vec<Card> {
        let percent = |share: f32| format!("{:.0}%", share * 100.0);
        let mut all = vec![];
        let mut add = |name, value: Option<String>, about: String, curve: &[f32]| {
            all.extend(value.map(|value| Card { name, value, about, curve: curve.to_vec() }));
        };
        let last = |curve: &[f32]| curve.last().copied().map(percent);
        let heat = self.heat.map_or(String::new(), |heat| format!("NVIDIA {heat} °C"));
        let gb = |bytes: u64| bytes as f64 / f64::from(1 << 30);
        add(t("Processor"), last(&self.cpu), String::new(), &self.cpu);
        add(t("Graphics"), last(&self.gpu), heat, &self.gpu);
        add(t("Memory"), last(&self.memory), say!("{} of {} GB", format!("{:.1}", gb(self.bytes.0)), format!("{:.1}", gb(self.bytes.1))), &self.memory);
        // A quiet network isn't blown up to a busy one.
        let most = self.network.iter().copied().fold(1e6, f32::max);
        let network: Vec<_> = self.network.iter().map(|n| n / most).collect();
        add(t("Network"), network.last().map(|_| format!("↓ {} Mbps", mbps(self.down))), format!("↑ {} Mbps", mbps(self.up)), &network);
        if let Some((percent, plugged)) = self.battery {
            add(t("Battery"), Some(format!("{percent}%")), if plugged { t("Plugged in") } else { t("On battery") }.into(), &[]);
        }
        all
    }

    #[cfg(test)]
    pub fn example() -> Self {
        let curve = |n: f32| (0..SECONDS).map(|i| ((i as f32 / n).sin() + 1.0) / 2.0).collect::<Vec<_>>();
        Self {
            cpu: curve(5.0), gpu: curve(9.0), memory: vec![0.61; 20], network: curve(3.0).iter().map(|n| n * 9e7).collect(),
            down: 94.2e6, up: 1.2e6, bytes: (10 << 30, 16 << 30), heat: Some(52), battery: Some((80, true)),
        }
    }
}

fn mbps(bits: f64) -> String {
    let n = bits / 1e6;
    if n < 100.0 { format!("{n:.1}") } else { format!("{n:.0}") }
}

fn push(curve: &mut Vec<f32>, value: f32) {
    if curve.len() == SECONDS {
        curve.remove(0);
    }
    curve.push(value);
}

/// Measures once a second on its own thread, until it is dropped.
pub struct Meter(Arc<Mutex<Load>>);

impl Meter {
    pub fn start() -> Self {
        let load = Arc::new(Mutex::new(Load::default()));
        let shared = load.clone();
        std::thread::spawn(move || {
            let mut sources = Sources::open();
            // The first look only gives something to compare with.
            sources.read(&mut Load::default());
            while Arc::strong_count(&shared) > 1 {
                sleep(Duration::from_secs(1));
                let mut next = shared.lock().unwrap().clone();
                sources.read(&mut next);
                *shared.lock().unwrap() = next;
            }
        });
        Self(load)
    }

    pub fn load(&self) -> Load {
        self.0.lock().unwrap().clone()
    }
}

struct Sources {
    /// Idle and all time of the processor.
    cpu: (u64, u64),
    /// Bytes in and out, and when.
    network: Option<(u64, u64, Instant)>,
    graphics: Option<Graphics>,
    nvidia: Option<Nvidia>,
}

impl Sources {
    fn open() -> Self {
        Self { cpu: (0, 0), network: None, graphics: Graphics::open(), nvidia: Nvidia::open() }
    }

    fn read(&mut self, load: &mut Load) {
        if let Some((idle, all)) = processor() {
            let (was_idle, was_all) = std::mem::replace(&mut self.cpu, (idle, all));
            push(&mut load.cpu, busy(idle.saturating_sub(was_idle), all.saturating_sub(was_all)));
        }
        if let Some(share) = self.graphics.as_ref().and_then(Graphics::read) {
            push(&mut load.gpu, share);
        }
        let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut memory) }.is_ok() && memory.ullTotalPhys > 0 {
            load.bytes = (memory.ullTotalPhys - memory.ullAvailPhys, memory.ullTotalPhys);
            push(&mut load.memory, (load.bytes.0 as f64 / load.bytes.1 as f64) as f32);
        }
        if let Some((down, up)) = traffic() {
            let now = Instant::now();
            if let Some((was_down, was_up, at)) = self.network.replace((down, up, now)) {
                let speed = |now: u64, was: u64| now.saturating_sub(was) as f64 * 8.0 / now_since(at);
                (load.down, load.up) = (speed(down, was_down), speed(up, was_up));
                push(&mut load.network, (load.down + load.up) as f32);
            }
        }
        load.heat = self.nvidia.as_ref().and_then(Nvidia::heat);
        load.battery = battery();
    }
}

fn now_since(at: Instant) -> f64 {
    at.elapsed().as_secs_f64().max(0.001)
}

fn busy(idle: u64, all: u64) -> f32 {
    if all == 0 { 0.0 } else { (1.0 - idle as f64 / all as f64).clamp(0.0, 1.0) as f32 }
}

fn processor() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = Default::default();
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let time = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    // Windows counts idle time as the kernel's too.
    Some((time(idle), time(kernel) + time(user)))
}

/// All bytes in and out through the real network cards; a VPN's would count twice.
fn traffic() -> Option<(u64, u64)> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    unsafe {
        GetIfTable2(&mut table).ok().ok()?;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        // The first bit is a real card, the second one of the layers above it.
        let real = rows.iter().filter(|r| r.InterfaceAndOperStatusFlags._bitfield & 3 == 1 && r.OperStatus == IfOperStatusUp);
        let sum = real.fold((0, 0), |(down, up), r| (down + r.InOctets, up + r.OutOctets));
        FreeMibTable(table.cast());
        Some(sum)
    }
}

fn battery() -> Option<(u8, bool)> {
    let mut power = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut power) }.ok()?;
    // 128 is no battery, 255 unknown.
    (power.BatteryFlag < 128 && power.BatteryLifePercent <= 100).then_some((power.BatteryLifePercent, power.ACLineStatus == 1))
}

/// Windows' own counters for the graphics cards, as in Task Manager.
struct Graphics {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl Graphics {
    fn open() -> Option<Self> {
        let mut new = Self { query: Default::default(), counter: Default::default() };
        unsafe {
            if PdhOpenQueryW(None, 0, &mut new.query) != 0 {
                std::mem::forget(new);
                return None;
            }
            let found = PdhAddEnglishCounterW(new.query, w!(r"\GPU Engine(*)\Utilization Percentage"), 0, &mut new.counter);
            (found == 0).then_some(new)
        }
    }

    fn read(&self) -> Option<f32> {
        let (mut size, mut count) = (0, 0);
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, None) != PDH_MORE_DATA {
                return None;
            }
            // The names stand behind the items, in the same memory.
            let mut items = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (size as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>())];
            if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items.as_mut_ptr())) != 0 {
                return None;
            }
            let read = items[..count as usize].iter().filter(|i| i.FmtValue.CStatus <= PDH_CSTATUS_NEW_DATA);
            Some(busiest(read.filter_map(|i| Some((i.szName.to_string().ok()?, i.FmtValue.Anonymous.doubleValue)))))
        }
    }
}

impl Drop for Graphics {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// Each program has its share of each part of each card. A card is as busy as its busiest part.
fn busiest(shares: impl Iterator<Item = (String, f64)>) -> f32 {
    let mut parts: HashMap<String, f64> = HashMap::new();
    for (name, share) in shares {
        // "pid_1234_luid_0x0_0xC2B4_phys_0_eng_0_engtype_3D"
        let part = name.split_once("_luid_").map_or(name.as_str(), |(_, part)| part);
        *parts.entry(part.into()).or_default() += share;
    }
    (parts.into_values().fold(0.0, f64::max) / 100.0).clamp(0.0, 1.0) as f32
}

/// The driver's own library, which only PCs with an NVIDIA card have.
struct Nvidia {
    library: HMODULE,
    card: *mut c_void,
}

type Plain = unsafe extern "C" fn() -> i32;
type ByIndex = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type Temperature = unsafe extern "C" fn(*mut c_void, i32, *mut u32) -> i32;

impl Nvidia {
    /// One of its functions, as `F` describes it.
    unsafe fn function<F>(library: HMODULE, name: PCSTR) -> Option<F> {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        unsafe { GetProcAddress(library, name).map(|f| std::mem::transmute_copy(&f)) }
    }

    fn open() -> Option<Self> {
        unsafe {
            let library = LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            if Self::function::<Plain>(library, s!("nvmlInit_v2"))?() != 0 {
                return None;
            }
            let mut new = Self { library, card: std::ptr::null_mut() };
            (Self::function::<ByIndex>(library, s!("nvmlDeviceGetHandleByIndex_v2"))?(0, &mut new.card) == 0).then_some(new)
        }
    }

    fn heat(&self) -> Option<u32> {
        let mut heat = 0;
        unsafe { Self::function::<Temperature>(self.library, s!("nvmlDeviceGetTemperature"))?(self.card, 0, &mut heat) == 0 }.then_some(heat)
    }
}

impl Drop for Nvidia {
    fn drop(&mut self) {
        unsafe {
            if let Some(end) = Self::function::<Plain>(self.library, s!("nvmlShutdown")) {
                end();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_and_curves() {
        assert_eq!([busy(25, 100), busy(0, 0), busy(200, 100)], [0.75, 0.0, 0.0]);
        let part = |pid: u32, engine: &str, share| (format!("pid_{pid}_luid_0x0_0xC2B4_phys_0_{engine}"), share);
        let all = [part(1, "eng_0_engtype_3D", 30.0), part(2, "eng_0_engtype_3D", 20.0), part(2, "eng_5_engtype_VideoEncode", 40.0)];
        assert_eq!(busiest(all.into_iter()), 0.5);
        let mut curve = vec![];
        (0..100).for_each(|i| push(&mut curve, i as f32));
        assert_eq!((curve.len(), curve[0], curve[SECONDS - 1]), (SECONDS, 40.0, 99.0));
        // Before the first second there is nothing to show, and a desktop PC has no battery.
        assert!(Load::default().cards().is_empty());
        assert_eq!(Load::example().cards().len(), 5);
    }

    /// Prints this PC's numbers and what measuring them costs.
    #[test]
    #[ignore]
    fn this_pc_now() {
        let mut sources = Sources::open();
        let mut load = Load::default();
        for _ in 0..4 {
            let started = Instant::now();
            sources.read(&mut load);
            println!("took {:?}", started.elapsed());
            sleep(Duration::from_secs(1));
        }
        load.cards().iter().for_each(|c| println!("{}: {} {}", c.name, c.value, c.about));
    }
}
