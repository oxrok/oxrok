//! SSD1306 virtual device: reconstructs the 128x64 monochrome OLED
//! framebuffer from the GDDRAM binary output of the `ssd1306` or
//! `ssd1306_spi` decoder.
//!
//! The SSD1306 GDDRAM layout in horizontal addressing mode: bytes
//! arrive left-to-right, page-by-page (8 pages of 128 columns). Each
//! byte is a vertical column of 8 pixels, LSB at top. A full frame
//! is 1024 bytes.

use crate::decode::virtual_device::{
    Framebuffer, PixelFormat, VirtualDevice, VirtualDeviceDef, VirtualDeviceInfo,
};

/// Virtual device info for the I2C decoder.
pub static INFO: VirtualDeviceInfo = VirtualDeviceInfo {
    id: "ssd1306",
    name: "SSD1306 OLED",
    decoder_id: "ssd1306",
    binary_class: 0,
    width: 128,
    height: 64,
};

/// Virtual device info for the SPI decoder.
pub static INFO_SPI: VirtualDeviceInfo = VirtualDeviceInfo {
    id: "ssd1306_spi",
    name: "SSD1306 OLED (SPI)",
    decoder_id: "ssd1306_spi",
    binary_class: 0,
    width: 128,
    height: 64,
};

/// The virtual device definitions for the registry.
pub static DEF: VirtualDeviceDef =
    VirtualDeviceDef { info: &INFO, new: &|| Box::new(Ssd1306Display::new(128, 64)) };

/// The SPI variant.
pub static DEF_SPI: VirtualDeviceDef =
    VirtualDeviceDef { info: &INFO_SPI, new: &|| Box::new(Ssd1306Display::new(128, 64)) };


/// SSD1306 virtual display.
pub struct Ssd1306Display {
    fb: Framebuffer,
    gddram: Vec<u8>,
    cursor: usize,
    width: usize,
    height: usize,
}

impl Ssd1306Display {
    fn new(width: u32, height: u32) -> Self {
        let pages = height as usize / 8;
        let frame_size = width as usize * pages;
        Ssd1306Display {
            fb: Framebuffer::new(width, height, PixelFormat::Mono),
            gddram: vec![0; frame_size],
            cursor: 0,
            width: width as usize,
            height: height as usize,
        }
    }

    fn rebuild_framebuffer(&mut self) {
        let pages = self.height / 8;
        let w = self.width;
        let mut mono = vec![0u8; (w * self.height).div_ceil(8)];
        for page in 0..pages {
            for col in 0..w {
                let byte = self.gddram[page * w + col];
                for bit in 0..8 {
                    let y = page * 8 + bit;
                    if y >= self.height {
                        break;
                    }
                    if byte & (1 << bit) != 0 {
                        let pixel = y * w + col;
                        mono[pixel / 8] |= 1 << (7 - (pixel % 8));
                    }
                }
            }
        }
        self.fb.pixels = mono;
    }
}

impl VirtualDevice for Ssd1306Display {
    fn info(&self) -> &'static VirtualDeviceInfo {
        &INFO
    }

    fn feed(&mut self, data: &[u8]) {
        for &byte in data {
            if self.cursor < self.gddram.len() {
                self.gddram[self.cursor] = byte;
            }
            self.cursor += 1;
            if self.cursor >= self.gddram.len() {
                self.cursor = 0;
            }
        }
        self.rebuild_framebuffer();
    }

    fn framebuffer(&self) -> &Framebuffer {
        &self.fb
    }

    fn reset(&mut self) {
        self.gddram.fill(0);
        self.cursor = 0;
        self.rebuild_framebuffer();
    }
}
