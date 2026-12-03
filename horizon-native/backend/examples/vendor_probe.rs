// SPDX-License-Identifier: LGPL-3.0-or-later
//! Resolve the exports of an original shim without initializing the GPU SDK.

use std::{error::Error, path::Path};

use caustica_horizon_vulkan::vendor::{Fsr, Ngx, Nrd, Xess};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let vendor = args.next().ok_or("expected ngx, fsr, nrd or xess")?;
    let path = args
        .next()
        .ok_or("expected the path to the original shim library")?;
    let path = Path::new(&path).canonicalize()?;
    // The caller supplies an original Caustica CI artifact. No SDK state is created.
    unsafe {
        match vendor.to_str().ok_or("invalid vendor name")? {
            "ngx" => drop(Ngx::load(&path)?),
            "fsr" => drop(Fsr::load(&path)?),
            "nrd" => drop(Nrd::load(&path)?),
            "xess" => drop(Xess::load(&path)?),
            _ => return Err("expected ngx, fsr, nrd or xess".into()),
        }
    }
    println!("Resolved the original {:?} shim exports.", vendor);
    Ok(())
}
