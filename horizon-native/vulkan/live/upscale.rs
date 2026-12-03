// SPDX-License-Identifier: LGPL-3.0-or-later

use std::{
    ffi::{OsStr, c_void},
    path::PathBuf,
    ptr::NonNull,
};

use super::Result;
use ash::{
    Device, Instance,
    vk::{self, Handle},
};
use caustica_horizon_vulkan::vendor::{Fsr, Ngx, Xess};

#[derive(Clone, Copy)]
pub struct Image {
    pub image: vk::Image,
    pub view: vk::ImageView,
    pub format: vk::Format,
    pub size: [u32; 2],
}

pub struct Inputs<'a> {
    pub color: Image,
    pub depth: Image,
    pub motion: Image,
    pub diffuse: Image,
    pub specular: Image,
    pub normal: Image,
    pub specular_motion: Image,
    pub output: Image,
    pub jitter: [f32; 2],
    pub frame_ms: f32,
    pub fov: f32,
    pub reset: bool,
    pub view: &'a mut [[f32; 4]; 4],
    pub projection: &'a mut [[f32; 4]; 4],
}

pub struct Upscaler {
    kind: Vendor,
    pub size: [u32; 2],
}

enum Vendor {
    Fsr {
        library: Fsr,
        feature: NonNull<c_void>,
    },
    Xess {
        library: Xess,
    },
    Dlss {
        library: Ngx,
        feature: NonNull<c_void>,
        device: vk::Device,
    },
}

// The original shims are used only on Horizon's render thread, never from the submit worker.
impl Upscaler {
    pub unsafe fn new(
        mode: &str,
        instance: &Instance,
        raw: &Device,
        physical: vk::PhysicalDevice,
        command: vk::CommandBuffer,
        output: [u32; 2],
    ) -> Result<Self> {
        let [width, height] = output;
        let dir = std::fs::canonicalize(PathBuf::from(
            std::env::var_os("CAUSTICA_VENDOR_DIR")
                .ok_or("CAUSTICA_VENDOR_DIR must point to Caustica's original native libraries")?,
        ))?;
        let gdpa = instance.fp_v1_0().get_device_proc_addr as usize;
        let device = raw.handle();
        let mut size = [width, height];
        let (input_width, input_height) = size.split_at_mut(1);
        let kind = match mode {
            "fsr" if cfg!(target_os = "windows") => {
                let runtime = wide(dir.join("amd_fidelityfx_vk.dll").as_os_str());
                let library = unsafe { Fsr::load(&dir.join("fsrshim.dll")) }?;
                status(
                    unsafe {
                        (library.init)(
                            device.as_raw(),
                            physical.as_raw(),
                            gdpa as u64,
                            runtime.as_ptr(),
                        )
                    },
                    "FidelityFX initialization",
                )?;
                status(
                    unsafe {
                        (library.query_render_size)(
                            1,
                            width,
                            height,
                            input_width.as_mut_ptr(),
                            input_height.as_mut_ptr(),
                        )
                    },
                    "FSR Quality resolution",
                )?;
                let [w, h] = size;
                let feature = NonNull::new(unsafe {
                    (library.create_upscaler)(w, h, width, height, 1 | 8 | 16 | 32)
                })
                .ok_or_else(|| {
                    format!("FSR create returned {}", unsafe { (library.last_result)() })
                })?;
                Vendor::Fsr { library, feature }
            }
            "xess" if cfg!(target_os = "windows") => {
                let runtime = wide(dir.join("libxess.dll").as_os_str());
                let library = unsafe { Xess::load(&dir.join("xessshim.dll")) }?;
                status(
                    unsafe { (library.init)(device.as_raw(), gdpa as u64, runtime.as_ptr()) },
                    "XeSS initialization",
                )?;
                let result = (|| {
                    status(
                        unsafe {
                            (library.create_context)(instance.handle().as_raw(), physical.as_raw())
                        },
                        "XeSS context",
                    )?;
                    status(
                        unsafe {
                            (library.query_input_resolution)(
                                width,
                                height,
                                103,
                                input_width.as_mut_ptr(),
                                input_height.as_mut_ptr(),
                            )
                        },
                        "XeSS Quality resolution",
                    )?;
                    status(
                        unsafe { (library.init_upscaler)(width, height, 103, 2) },
                        "XeSS upscaler",
                    )
                })();
                if let Err(error) = result {
                    unsafe { (library.shutdown)() };
                    return Err(error);
                }
                Vendor::Xess { library }
            }
            "dlss" => {
                let library = unsafe {
                    Ngx::load(&dir.join(if cfg!(windows) {
                        "ngxshim.dll"
                    } else {
                        "libngxshim.so"
                    }))
                }?;
                let data = std::env::var_os("CAUSTICA_NGX_DATA")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| {
                        std::env::current_dir()
                            .unwrap_or_else(|_| PathBuf::from("."))
                            .join("caustica-ngx")
                    });
                std::fs::create_dir_all(&data)?;
                let data = wide(data.as_os_str());
                let features = wide(dir.as_os_str());
                ngx_status(
                    unsafe {
                        (library.init)(
                            0,
                            data.as_ptr(),
                            instance.handle(),
                            physical,
                            device,
                            std::ptr::null_mut(),
                            gdpa as *mut c_void,
                            features.as_ptr(),
                        )
                    },
                    "NGX initialization",
                )?;
                let result = (|| {
                    if unsafe { (library.dlssd_available)() } == 0 {
                        return Err(
                            "DLSS Ray Reconstruction is unavailable on this Vulkan device".into(),
                        );
                    }
                    let mut sharpness = 0.0;
                    ngx_status(
                        unsafe {
                            (library.query_optimal_dlssd)(
                                width,
                                height,
                                2,
                                input_width.as_mut_ptr(),
                                input_height.as_mut_ptr(),
                                &mut sharpness,
                            )
                        },
                        "DLSS Quality resolution",
                    )?;
                    let (w, h) = (input_width[0], input_height[0]);
                    NonNull::new(unsafe {
                        (library.create_dlssd)(command, w, h, width, height, 2, 1 | 2 | 8 | 64, 0)
                    })
                    .ok_or_else(|| {
                        format!("DLSS Ray Reconstruction create returned {:#x}", unsafe {
                            (library.last_result)()
                        })
                        .into()
                    })
                })();
                let feature = match result {
                    Ok(feature) => feature,
                    Err(error) => {
                        unsafe { (library.shutdown)(device) };
                        return Err(error);
                    }
                };
                Vendor::Dlss {
                    library,
                    feature,
                    device,
                }
            }
            _ => return Err(format!("upscaler {mode} is unavailable on this platform").into()),
        };
        if size.contains(&0) || size[0] > width || size[1] > height {
            return Err("the upscaler returned an invalid render extent".into());
        }
        Ok(Self { kind, size })
    }

    /// # Safety
    /// The matching SDK job and images are live, with inputs in GENERAL and
    /// synchronized from Caustica's ray stage. The output remains GENERAL.
    pub unsafe fn record(&self, cmd: vk::CommandBuffer, f: Inputs<'_>) -> Result<()> {
        let [w, h] = f.color.size;
        let [width, height] = f.output.size;
        let [jx, jy] = f.jitter;
        unsafe {
            match &self.kind {
                Vendor::Fsr { library, feature } => status(
                    (library.dispatch_upscale)(
                        feature.as_ptr(),
                        cmd.as_raw(),
                        f.color.image.as_raw(),
                        f.color.format.as_raw() as u32,
                        f.depth.image.as_raw(),
                        f.depth.format.as_raw() as u32,
                        f.motion.image.as_raw(),
                        f.motion.format.as_raw() as u32,
                        0,
                        0,
                        f.output.image.as_raw(),
                        f.output.format.as_raw() as u32,
                        w,
                        h,
                        width,
                        height,
                        jx,
                        jy,
                        f.frame_ms,
                        i32::from(f.reset),
                        f32::MAX,
                        0.05,
                        f.fov,
                    ),
                    "FSR dispatch",
                ),
                Vendor::Xess { library } => status(
                    (library.execute)(
                        cmd.as_raw(),
                        f.color.image.as_raw(),
                        f.color.view.as_raw(),
                        f.color.format.as_raw(),
                        w,
                        h,
                        f.motion.image.as_raw(),
                        f.motion.view.as_raw(),
                        f.motion.format.as_raw(),
                        w,
                        h,
                        f.depth.image.as_raw(),
                        f.depth.view.as_raw(),
                        f.depth.format.as_raw(),
                        f.output.image.as_raw(),
                        f.output.view.as_raw(),
                        f.output.format.as_raw(),
                        width,
                        height,
                        jx,
                        jy,
                        i32::from(f.reset),
                        1,
                    ),
                    "XeSS dispatch",
                ),
                Vendor::Dlss {
                    library, feature, ..
                } => ngx_status(
                    (library.evaluate_dlssd)(
                        cmd,
                        feature.as_ptr(),
                        f.color.view,
                        f.color.image,
                        f.color.format.as_raw(),
                        f.depth.view,
                        f.depth.image,
                        f.depth.format.as_raw(),
                        f.motion.view,
                        f.motion.image,
                        f.motion.format.as_raw(),
                        f.diffuse.view,
                        f.diffuse.image,
                        f.diffuse.format.as_raw(),
                        f.specular.view,
                        f.specular.image,
                        f.specular.format.as_raw(),
                        f.normal.view,
                        f.normal.image,
                        f.normal.format.as_raw(),
                        f.specular_motion.view,
                        f.specular_motion.image,
                        f.specular_motion.format.as_raw(),
                        vk::ImageView::null(),
                        vk::Image::null(),
                        0,
                        f.output.view,
                        f.output.image,
                        f.output.format.as_raw(),
                        w,
                        h,
                        width,
                        height,
                        jx,
                        jy,
                        1.,
                        1.,
                        i32::from(f.reset),
                        f.frame_ms,
                        f.view.as_mut_ptr().cast(),
                        f.projection.as_mut_ptr().cast(),
                    ),
                    "DLSS Ray Reconstruction dispatch",
                ),
            }
        }
    }
}

impl Drop for Upscaler {
    fn drop(&mut self) {
        unsafe {
            match &self.kind {
                Vendor::Fsr { library, feature } => {
                    (library.destroy_upscaler)(feature.as_ptr());
                }
                Vendor::Xess { library } => (library.shutdown)(),
                Vendor::Dlss {
                    library,
                    feature,
                    device,
                } => {
                    (library.release)(feature.as_ptr());
                    (library.shutdown)(*device);
                }
            }
        }
    }
}

fn status(code: i32, operation: &str) -> Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(format!("{operation} returned {code:#x}").into())
    }
}

fn ngx_status(code: i32, operation: &str) -> Result<()> {
    if (code as u32 & 0xfff0_0000) != 0xbad0_0000 {
        Ok(())
    } else {
        Err(format!("{operation} returned {code:#x}").into())
    }
}

#[cfg(windows)]
fn wide(path: &OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(not(windows))]
fn wide(path: &OsStr) -> Vec<i32> {
    path.to_string_lossy()
        .chars()
        .map(|ch| ch as i32)
        .chain(std::iter::once(0))
        .collect()
}
