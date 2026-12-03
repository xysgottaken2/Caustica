// SPDX-License-Identifier: LGPL-3.0-or-later
//! Dynamic bindings to Caustica's original vendor shims. The function tables
//! are generated from their C exports so the Rust ABI follows the Java mod.

use std::{ffi::c_void, path::Path};

use ash::vk;
use libloading::Library;

#[cfg(windows)]
type WideChar = u16;
#[cfg(not(windows))]
type WideChar = i32;

include!(concat!(env!("OUT_DIR"), "/vendor.rs"));
