//! The desktop as the graphics card has it, picture by picture as it changes: it is copied, cut to
//! what is wanted and made half its size over there, and only that comes to the processor. Quick
//! enough for what moves behind the glass to move as it does without it.

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_SRV_DIMENSION_TEXTURE2D};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Error, Interface, Result};

/// A part of the monitor, in its pixels: left, top, width and height, the last two even.
pub type Area = [u32; 4];

pub struct Eye {
    desktop: IDXGIOutputDuplication,
    small: Small,
    /// The newest picture of the whole monitor.
    whole: Option<ID3D11Texture2D>,
}

impl Eye {
    /// For the monitor with this handle.
    pub fn open(monitor: isize) -> Result<Self> {
        // SAFETY: plain Direct3D calls, whose objects count their own users.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            for card in (0..).map_while(|i| factory.EnumAdapters1(i).ok()) {
                for output in (0..).map_while(|i| card.EnumOutputs(i).ok()) {
                    if output.GetDesc()?.Monitor.0 as isize != monitor {
                        continue;
                    }
                    let (mut device, mut context) = (None, None);
                    let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
                    D3D11CreateDevice(
                        &card,
                        D3D_DRIVER_TYPE_UNKNOWN,
                        HMODULE::default(),
                        flags,
                        None,
                        D3D11_SDK_VERSION,
                        Some(&mut device),
                        None,
                        Some(&mut context),
                    )?;
                    let (Some(device), Some(context)) = (device, context) else { return Err(unfit()) };
                    let desktop = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
                    // A monitor on its side comes lying down.
                    if ![DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED].contains(&desktop.GetDesc().Rotation) {
                        return Err(unfit());
                    }
                    return Ok(Self { desktop, small: Small { device, context, made: None }, whole: None });
                }
            }
        }
        Err(unfit())
    }

    /// Waits up to `wait` milliseconds for the desktop to change, and says whether it has. An error
    /// means that this eye is shut for good: the screen was locked, or its settings changed.
    pub fn look(&mut self, wait: u32) -> Result<bool> {
        // SAFETY: as above; the picture is given back before the next one is asked for.
        unsafe {
            let (mut info, mut picture) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match self.desktop.AcquireNextFrame(wait, &mut info, &mut picture) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
                other => other?,
            }
            // Only the pointer moved, otherwise.
            let new = info.LastPresentTime != 0 || self.whole.is_none();
            let kept = if new { picture.ok_or_else(unfit).and_then(|p| self.keep(&p.cast()?)) } else { Ok(()) };
            self.desktop.ReleaseFrame()?;
            kept.map(|()| new)
        }
    }

    unsafe fn keep(&mut self, picture: &ID3D11Texture2D) -> Result<()> {
        unsafe {
            if self.whole.is_none() {
                let mut like = D3D11_TEXTURE2D_DESC::default();
                picture.GetDesc(&mut like);
                if like.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                    return Err(unfit());
                }
                self.whole = Some(self.small.texture(like.Width, like.Height, 1, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0, 0)?);
            }
            if let Some(whole) = &self.whole {
                self.small.context.CopyResource(whole, picture);
            }
        }
        Ok(())
    }

    /// Whether there has been a picture yet.
    pub fn ready(&self) -> bool {
        self.whole.is_some()
    }

    /// `area` of the newest picture, half as wide and as high, as BGRA.
    pub fn half(&mut self, area: Area) -> Result<Vec<u8>> {
        let whole = self.whole.clone().ok_or_else(unfit)?;
        self.small.half(&whole, area)
    }
}

/// This monitor can't be looked at this way.
fn unfit() -> Error {
    Error::from_hresult(DXGI_ERROR_UNSUPPORTED)
}

/// What makes a picture half its size.
struct Small {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    /// For which size, the texture with its half, how that is read, and the copy the processor gets.
    made: Option<(u32, u32, ID3D11Texture2D, ID3D11ShaderResourceView, ID3D11Texture2D)>,
}

impl Small {
    #[allow(clippy::too_many_arguments)]
    fn texture(&self, w: u32, h: u32, levels: u32, usage: D3D11_USAGE, bind: D3D11_BIND_FLAG, read: u32, misc: u32) -> Result<ID3D11Texture2D> {
        let what = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: levels,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: usage,
            BindFlags: bind.0 as u32,
            CPUAccessFlags: read,
            MiscFlags: misc,
        };
        let mut made = None;
        // SAFETY: as above.
        unsafe { self.device.CreateTexture2D(&what, None, Some(&mut made))? };
        made.ok_or_else(unfit)
    }

    fn half(&mut self, from: &ID3D11Texture2D, [x, y, w, h]: Area) -> Result<Vec<u8>> {
        // SAFETY: as above. The copy is only read while it is mapped, row by row as far as each goes.
        unsafe {
            if self.made.as_ref().is_none_or(|m| (m.0, m.1) != (w, h)) {
                let both = D3D11_BIND_FLAG(D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0);
                let full = self.texture(w, h, 2, D3D11_USAGE_DEFAULT, both, 0, D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32)?;
                let how = D3D11_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 2 } },
                };
                let mut view = None;
                self.device.CreateShaderResourceView(&full, Some(&how), Some(&mut view))?;
                let copy = self.texture(w / 2, h / 2, 1, D3D11_USAGE_STAGING, D3D11_BIND_FLAG(0), D3D11_CPU_ACCESS_READ.0 as u32, 0)?;
                self.made = Some((w, h, full, view.ok_or_else(unfit)?, copy));
            }
            let Some((.., full, view, copy)) = &self.made else { return Err(unfit()) };
            let cut = D3D11_BOX { left: x, top: y, front: 0, right: x + w, bottom: y + h, back: 1 };
            self.context.CopySubresourceRegion(full, 0, 0, 0, 0, from, 0, Some(&cut));
            self.context.GenerateMips(view);
            self.context.CopySubresourceRegion(copy, 0, 0, 0, 0, full, 1, None);
            let mut there = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(copy, 0, D3D11_MAP_READ, 0, Some(&mut there))?;
            let (row, rows) = (w as usize / 2 * 4, h as usize / 2);
            let mut pixels = Vec::with_capacity(row * rows);
            for i in 0..rows {
                pixels.extend_from_slice(std::slice::from_raw_parts(there.pData.cast::<u8>().add(i * there.RowPitch as usize), row));
            }
            self.context.Unmap(copy, 0);
            Ok(pixels)
        }
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;

    use super::*;

    #[test]
    fn a_part_of_a_picture_comes_back_half_its_size() {
        // SAFETY: as above; the first picture is 64 x 40 x 4 bytes.
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .unwrap();
            let mut small = Small { device: device.unwrap(), context: context.unwrap(), made: None };
            let from = small.texture(64, 40, 1, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0, 0).unwrap();
            // Its place says each pixel's colour.
            let px: Vec<u8> = (0..40u32).flat_map(|y| (0..64u32).flat_map(move |x| [x as u8 * 4, y as u8 * 6, 200, 255])).collect();
            small.context.UpdateSubresource(&from, 0, None, px.as_ptr().cast(), 64 * 4, 0);
            for [x, y, w, h] in [[0, 0, 64, 40], [10, 6, 32, 20], [10, 6, 32, 20], [31, 7, 6, 4]] {
                let got = small.half(&from, [x, y, w, h]).unwrap();
                assert_eq!(got.len() as u32, w / 2 * (h / 2) * 4);
                for (i, p) in got.chunks_exact(4).enumerate() {
                    let (px, py) = (x + i as u32 % (w / 2) * 2, y + i as u32 / (w / 2) * 2);
                    // The mean of two by two.
                    assert!(p[0].abs_diff((px * 4 + 2) as u8) <= 1 && p[1].abs_diff((py * 6 + 3) as u8) <= 1 && p[2] == 200, "{p:?} at {px}, {py}");
                }
            }
        }
    }
}
