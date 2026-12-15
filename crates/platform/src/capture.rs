use ::windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::*,
    Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ExtendedColorType, RgbImage, codecs::jpeg::JpegEncoder, imageops};

struct MemoryDc(HDC);
impl Drop for MemoryDc {
    fn drop(&mut self) {
        let _ = unsafe { DeleteDC(self.0) };
    }
}

struct Bitmap(HGDIOBJ);
impl Drop for Bitmap {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.0) };
    }
}

pub fn jpeg(hwnd: HWND, width: u32, height: u32) -> Result<String> {
    ensure!(
        width <= 4096 && height <= 4096 && width > 0 && height > 0,
        "Window capture is out of bounds"
    );
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let mut bits = std::ptr::null_mut();
        let bitmap =
            Bitmap(CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?.into());
        ensure!(!bits.is_null(), "Window capture buffer unavailable");
        let dc = MemoryDc(CreateCompatibleDC(None));
        ensure!(!dc.0.is_invalid(), "Window capture context unavailable");
        let previous = SelectObject(dc.0, bitmap.0);
        ensure!(
            !previous.is_invalid(),
            "Could not select the window capture buffer"
        );
        let printed = PrintWindow(hwnd, dc.0, PRINT_WINDOW_FLAGS(2));
        let flushed = GdiFlush();
        let _ = SelectObject(dc.0, previous);
        ensure!(
            printed.as_bool() && flushed.as_bool(),
            "The selected window does not support capture"
        );
        let pixels =
            std::slice::from_raw_parts(bits.cast::<u8>(), width as usize * height as usize * 4);
        let rgb: Vec<u8> = pixels
            .chunks_exact(4)
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect();
        let frame = RgbImage::from_raw(width, height, rgb)
            .expect("GDI capture dimensions match the buffer");
        let frame = if width.max(height) > 1024 {
            let scale = width.max(height);
            imageops::resize(
                &frame,
                (width * 1024 / scale).max(1),
                (height * 1024 / scale).max(1),
                imageops::FilterType::Triangle,
            )
        } else {
            frame
        };
        let mut data = Vec::new();
        JpegEncoder::new_with_quality(&mut data, 75).encode(
            frame.as_raw(),
            frame.width(),
            frame.height(),
            ExtendedColorType::Rgb8,
        )?;
        Ok(STANDARD.encode(data))
    }
}
