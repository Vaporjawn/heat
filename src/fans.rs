//! Fan speeds from the System Management Controller (SMC). Reading the SMC needs
//! no root; it is the same private interface Activity Monitor-style tools use.
//! Every failure is silent: no fans (Mac mini idle, some Airs) just means no rows.

use std::ffi::{c_char, c_void, CString};
use std::mem::size_of;

use crate::model::Fan;

const KERNEL_INDEX_SMC: u32 = 2;
const SMC_CMD_READ_KEY: u8 = 5;
const SMC_CMD_READ_KEYINFO: u8 = 9;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct KeyDataVers {
    major: u8,
    minor: u8,
    build: u8,
    reserved: u8,
    release: u16,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct KeyDataPLimit {
    version: u16,
    length: u16,
    cpu: u32,
    gpu: u32,
    mem: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct KeyDataKeyInfo {
    data_size: u32,
    data_type: u32,
    data_attributes: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct KeyData {
    key: u32,
    vers: KeyDataVers,
    p_limit: KeyDataPLimit,
    key_info: KeyDataKeyInfo,
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}

impl Default for KeyData {
    fn default() -> Self {
        // SAFETY: KeyData is plain old data; all-zero is a valid value.
        unsafe { std::mem::zeroed() }
    }
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> u32;
    fn IOServiceOpen(service: u32, owning_task: u32, kind: u32, connection: *mut u32) -> i32;
    fn IOServiceClose(connection: u32) -> i32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IOConnectCallStructMethod(
        connection: u32,
        selector: u32,
        input: *const c_void,
        input_size: usize,
        output: *mut c_void,
        output_size: *mut usize,
    ) -> i32;
    static mach_task_self_: u32;
}

fn fourcc(s: &str) -> u32 {
    s.bytes().fold(0u32, |acc, b| (acc << 8) | b as u32)
}

/// Decode an SMC value to a float. Apple Silicon reports `flt `; Intel reports `fpe2`/`sp78`.
pub fn decode(data_type: u32, bytes: &[u8]) -> Option<f32> {
    match data_type {
        t if t == fourcc("flt ") && bytes.len() >= 4 => {
            Some(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        }
        t if t == fourcc("fpe2") && bytes.len() >= 2 => {
            Some((((bytes[0] as u32) << 6) + ((bytes[1] as u32) >> 2)) as f32)
        }
        t if t == fourcc("ui8 ") && !bytes.is_empty() => Some(bytes[0] as f32),
        t if t == fourcc("ui16") && bytes.len() >= 2 => {
            Some(u16::from_be_bytes([bytes[0], bytes[1]]) as f32)
        }
        _ => None,
    }
}

struct Smc {
    connection: u32,
}

impl Smc {
    fn open() -> Option<Self> {
        let name = CString::new("AppleSMC").ok()?;
        // SAFETY: standard IOKit service lookup; every handle is released in Drop.
        unsafe {
            let matching = IOServiceMatching(name.as_ptr());
            if matching.is_null() {
                return None;
            }
            let service = IOServiceGetMatchingService(0, matching);
            if service == 0 {
                return None;
            }
            let mut connection = 0u32;
            let status = IOServiceOpen(service, mach_task_self_, 0, &mut connection);
            IOObjectRelease(service);
            (status == 0).then_some(Smc { connection })
        }
    }

    fn call(&self, input: &KeyData) -> Option<KeyData> {
        let mut output = KeyData::default();
        let mut output_size = size_of::<KeyData>();
        // SAFETY: both buffers are repr(C) structs of the size the SMC driver expects (80 bytes).
        let status = unsafe {
            IOConnectCallStructMethod(
                self.connection,
                KERNEL_INDEX_SMC,
                input as *const KeyData as *const c_void,
                size_of::<KeyData>(),
                &mut output as *mut KeyData as *mut c_void,
                &mut output_size,
            )
        };
        (status == 0 && output.result == 0).then_some(output)
    }

    fn read(&self, key: &str) -> Option<f32> {
        let mut input = KeyData {
            key: fourcc(key),
            data8: SMC_CMD_READ_KEYINFO,
            ..Default::default()
        };
        let info = self.call(&input)?.key_info;
        input.key_info.data_size = info.data_size;
        input.data8 = SMC_CMD_READ_KEY;
        let data = self.call(&input)?;
        decode(
            info.data_type,
            &data.bytes[..(info.data_size as usize).min(32)],
        )
    }
}

impl Drop for Smc {
    fn drop(&mut self) {
        // SAFETY: the connection was opened by `open` and is closed exactly once.
        unsafe {
            IOServiceClose(self.connection);
        }
    }
}

/// Every fan the SMC reports, or an empty list when there are none (or no access).
pub fn read_fans() -> Vec<Fan> {
    let Some(smc) = Smc::open() else {
        return Vec::new();
    };
    let count = smc.read("FNum").unwrap_or(0.0) as u8;
    (0..count.min(8))
        .filter_map(|index| {
            let rpm = smc.read(&format!("F{index}Ac"))?;
            Some(Fan {
                index,
                rpm,
                min_rpm: smc.read(&format!("F{index}Mn")),
                max_rpm: smc.read(&format!("F{index}Mx")),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_layout_matches_the_smc_driver() {
        assert_eq!(size_of::<KeyData>(), 80);
        assert_eq!(std::mem::offset_of!(KeyData, key_info), 28);
        assert_eq!(std::mem::offset_of!(KeyData, result), 40);
        assert_eq!(std::mem::offset_of!(KeyData, data32), 44);
        assert_eq!(std::mem::offset_of!(KeyData, bytes), 48);
    }

    #[test]
    fn decodes_floats_and_fixed_point() {
        let flt = 2310.5f32.to_le_bytes();
        assert_eq!(decode(fourcc("flt "), &flt), Some(2310.5));
        // fpe2: 0x2328 -> (0x23 << 6) + (0x28 >> 2) = 2240 + 10
        assert_eq!(decode(fourcc("fpe2"), &[0x23, 0x28]), Some(2250.0));
        assert_eq!(decode(fourcc("ui8 "), &[2]), Some(2.0));
        assert_eq!(decode(fourcc("zzzz"), &[1, 2, 3, 4]), None);
        assert_eq!(decode(fourcc("flt "), &[1, 2]), None);
    }

    #[test]
    fn fourcc_packs_big_endian() {
        assert_eq!(fourcc("FNum"), 0x464E756D);
    }
}
