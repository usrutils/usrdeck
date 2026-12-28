// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The numbers that the task manager has: use and memory from the performance counters, the
//! temperature from the graphics kernel. The library of NVIDIA would not know more, and would keep
//! the second card of a laptop awake.

use std::collections::HashMap;

use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID,
    D3DKMT_QUERYADAPTERINFO, D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
    KMTQAITYPE_ADAPTERPERFDATA,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, LUID};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};
use windows::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W,
    PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::core::{PCWSTR, w};

use super::Reading;

pub struct Gpu {
    id: LUID,
    /// How the names of its counters go on after the process, such as `luid_0x0_0x1a_phys_0`.
    name: String,
    /// Of its own, in bytes.
    memory: f32,
    counters: Option<Counters>,
}

impl Gpu {
    /// The card with the most memory, because the one in the processor is seldom meant.
    pub fn find() -> Option<Self> {
        let mut cards: Vec<DXGI_ADAPTER_DESC1> = Vec::new();
        // SAFETY: only questions. The list ends with an error.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            let all = (0..).map_while(|number| factory.EnumAdapters1(number).ok());
            cards.extend(all.filter_map(|card| card.GetDesc1().ok()));
        }
        let is_card =
            |card: &DXGI_ADAPTER_DESC1| card.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0;
        let best = cards.into_iter().filter(is_card);
        let best = best.max_by_key(|card| card.DedicatedVideoMemory)?;
        Some(Self {
            id: best.AdapterLuid,
            name: name_of(best.AdapterLuid),
            memory: best.DedicatedVideoMemory as f32,
            counters: Counters::open(),
        })
    }

    pub fn read(&self) -> Reading {
        let (load, used) = match &self.counters {
            Some(counters) => counters.read(&self.name),
            None => (None, None),
        };
        Reading {
            load,
            memory: used
                .map(|used| (used, self.memory))
                .filter(|(_, all)| *all > 0.0),
            heat: heat(self.id),
        }
    }
}

fn name_of(id: LUID) -> String {
    format!("luid_0x{:08x}_0x{:08x}_phys_0", id.HighPart, id.LowPart)
}

/// The use of each part of the card, summed up over all processes. The busiest part is what
/// people mean, or a game and a video at the same time would be more than everything.
fn busiest(values: &[(String, f64)], card: &str) -> Option<f32> {
    let mut parts: HashMap<&str, f64> = HashMap::new();
    for (name, value) in values {
        // `pid_12_luid_0x0_0x1a_phys_0_eng_3_engtype_3D`
        if let Some((_, part)) = name.split_once(card) {
            *parts.entry(part).or_default() += value;
        }
    }
    let most = parts.into_values().reduce(f64::max)?;
    Some((most / 100.0).clamp(0.0, 1.0) as f32)
}

struct Counters {
    query: PDH_HQUERY,
    load: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
}

// SAFETY: one thread after the other may use a query.
unsafe impl Send for Counters {}

impl Counters {
    fn open() -> Option<Self> {
        let mut new = Self {
            query: PDH_HQUERY::default(),
            load: PDH_HCOUNTER::default(),
            memory: PDH_HCOUNTER::default(),
        };
        // SAFETY: the names are texts that end, and the query is closed when `new` is dropped.
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut new.query) != ERROR_SUCCESS.0 {
                return None;
            }
            // These names are the same in every language.
            let load = w!(r"\GPU Engine(*)\Utilization Percentage");
            let memory = w!(r"\GPU Adapter Memory(*)\Dedicated Usage");
            let has_load = PdhAddEnglishCounterW(new.query, load, 0, &mut new.load);
            let has_memory = PdhAddEnglishCounterW(new.query, memory, 0, &mut new.memory);
            if has_load != ERROR_SUCCESS.0 || has_memory != ERROR_SUCCESS.0 {
                return None;
            }
            // The use is a difference, so this is where it starts.
            PdhCollectQueryData(new.query);
        }
        Some(new)
    }

    /// The use and the memory of a card.
    fn read(&self, card: &str) -> (Option<f32>, Option<f32>) {
        // SAFETY: the query is open.
        if unsafe { PdhCollectQueryData(self.query) } != ERROR_SUCCESS.0 {
            return (None, None);
        }
        let memory = values(self.memory).into_iter();
        let used = memory
            .filter(|(name, _)| name.starts_with(card))
            .map(|(_, value)| value as f32);
        (busiest(&values(self.load), card), used.reduce(|a, b| a + b))
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        // SAFETY: nobody uses it any more. Its counters go with it.
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// All instances of a counter with their names in small letters.
fn values(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
    let (mut size, mut count) = (0, 0);
    let format = PDH_FMT(PDH_FMT_DOUBLE.0);
    // SAFETY: the first call only asks for the size. The names are behind the entries in the same
    // memory, and the memory is made for entries, so their places fit.
    unsafe {
        if PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, None)
            != PDH_MORE_DATA
        {
            return Vec::new();
        }
        let one = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        let mut room: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> =
            Vec::with_capacity((size as usize).div_ceil(one));
        let place = Some(room.as_mut_ptr());
        if PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, place)
            != ERROR_SUCCESS.0
        {
            return Vec::new();
        }
        let items = std::slice::from_raw_parts(room.as_ptr(), count as usize);
        let good = items.iter().filter(|item| {
            matches!(
                item.FmtValue.CStatus,
                PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
            )
        });
        let read = good.filter_map(|item| {
            let name = item.szName.to_string().ok()?.to_lowercase();
            Some((name, item.FmtValue.Anonymous.doubleValue))
        });
        read.collect()
    }
}

/// In degrees Celsius. Older drivers do not tell it.
fn heat(id: LUID) -> Option<f32> {
    let mut card = D3DKMT_OPENADAPTERFROMLUID {
        AdapterLuid: id,
        hAdapter: 0,
    };
    let mut data = D3DKMT_ADAPTER_PERFDATA::default();
    // SAFETY: the place for the answer is valid and has the size that is told. The card is closed
    // again, so it can sleep.
    unsafe {
        if D3DKMTOpenAdapterFromLuid(&mut card).is_err() {
            return None;
        }
        let mut question = D3DKMT_QUERYADAPTERINFO {
            hAdapter: card.hAdapter,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: (&raw mut data).cast(),
            PrivateDriverDataSize: size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32,
        };
        let answer = D3DKMTQueryAdapterInfo(&mut question);
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
            hAdapter: card.hAdapter,
        });
        if answer.is_err() {
            return None;
        }
    }
    // It is in tenths, and 0 means that there is no sensor.
    (data.Temperature > 0).then_some(data.Temperature as f32 / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_busiest_part_counts() {
        let id = LUID {
            LowPart: 0xc2f3,
            HighPart: 0,
        };
        let card = name_of(id);
        assert_eq!(card, "luid_0x00000000_0x0000c2f3_phys_0");
        let one = |process, card: &str, part, value| {
            (format!("pid_{process}_{card}_eng_{part}_engtype_3d"), value)
        };
        let other = "luid_0x00000000_0x0000aaaa_phys_0";
        let values = [
            one(1, &card, 0, 20.0),
            one(2, &card, 0, 15.0),
            one(1, &card, 1, 30.0),
            one(3, other, 0, 90.0),
        ];
        assert_eq!(busiest(&values, &card), Some(0.35));
        assert_eq!(busiest(&[], &card), None);
    }

    /// `cargo test -p usrdeck-builtin card_of_this -- --ignored --nocapture`
    #[test]
    #[ignore = "depends on the computer"]
    fn card_of_this_computer() {
        let Some(gpu) = Gpu::find() else { return };
        for _ in 0..5 {
            std::thread::sleep(std::time::Duration::from_millis(500));
            println!("{:?}", gpu.read());
        }
    }
}
