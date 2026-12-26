//! Virtual devices: decoder-driven visualizations.
//!
//! A [`VirtualDevice`] consumes binary output from a protocol decoder
//! and maintains a visual representation — a framebuffer, a register
//! map, a state diagram — that the UI can render alongside the
//! waveform. The model mirrors [`super::Decoder`] and
//! [`super::DecoderDef`]: each virtual device has a static
//! [`VirtualDeviceInfo`] and a factory, registered in a
//! [`VirtualDeviceRegistry`].

/// Pixel format of the framebuffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// 1 bit per pixel, packed 8 pixels per byte, MSB first.
    Mono,
    /// 4-bit grayscale, 2 pixels per byte, high nibble first.
    Gray4,
    /// 8-bit RGBA, 4 bytes per pixel.
    Rgba,
}

/// A framebuffer that the UI can render.
#[derive(Clone, Debug)]
pub struct Framebuffer {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Pixel encoding.
    pub format: PixelFormat,
    /// Raw pixel data in `format` encoding.
    pub pixels: Vec<u8>,
}

impl Framebuffer {
    /// A blank framebuffer.
    pub fn new(width: u32, height: u32, format: PixelFormat) -> Self {
        let size = match format {
            PixelFormat::Mono => (width * height).div_ceil(8) as usize,
            PixelFormat::Gray4 => (width * height).div_ceil(2) as usize,
            PixelFormat::Rgba => (width * height * 4) as usize,
        };
        Framebuffer { width, height, format, pixels: vec![0; size] }
    }

    /// Converts to RGBA for rendering, regardless of the source format.
    pub fn to_rgba(&self) -> Vec<u8> {
        match self.format {
            PixelFormat::Rgba => self.pixels.clone(),
            PixelFormat::Mono => {
                let mut rgba = vec![0u8; (self.width * self.height * 4) as usize];
                for y in 0..self.height {
                    for x in 0..self.width {
                        let idx = (y * self.width + x) as usize;
                        let byte = idx / 8;
                        let bit = 7 - (idx % 8);
                        let on = if byte < self.pixels.len() {
                            self.pixels[byte] & (1 << bit) != 0
                        } else {
                            false
                        };
                        let v = if on { 255u8 } else { 0 };
                        let o = idx * 4;
                        rgba[o] = v;
                        rgba[o + 1] = v;
                        rgba[o + 2] = v;
                        rgba[o + 3] = 255;
                    }
                }
                rgba
            }
            PixelFormat::Gray4 => {
                let mut rgba = vec![0u8; (self.width * self.height * 4) as usize];
                for y in 0..self.height {
                    for x in 0..self.width {
                        let idx = (y * self.width + x) as usize;
                        let byte_idx = idx / 2;
                        let v = if byte_idx < self.pixels.len() {
                            let nibble = if idx.is_multiple_of(2) {
                                self.pixels[byte_idx] >> 4
                            } else {
                                self.pixels[byte_idx] & 0x0F
                            };
                            nibble * 17
                        } else {
                            0
                        };
                        let o = idx * 4;
                        rgba[o] = v;
                        rgba[o + 1] = v;
                        rgba[o + 2] = v;
                        rgba[o + 3] = 255;
                    }
                }
                rgba
            }
        }
    }
}

/// How a virtual device describes itself.
#[derive(Clone, Debug)]
pub struct VirtualDeviceInfo {
    /// Unique id, matching the decoder it visualizes.
    pub id: &'static str,
    /// Display name.
    pub name: &'static str,
    /// The decoder whose binary output this device consumes.
    pub decoder_id: &'static str,
    /// Which binary class to consume (index into `DecoderInfo::binary`).
    pub binary_class: usize,
    /// Default width in pixels.
    pub width: u32,
    /// Default height in pixels.
    pub height: u32,
}

/// A virtual device that reconstructs a visual from decoder output.
pub trait VirtualDevice: Send {
    /// What this device is.
    fn info(&self) -> &'static VirtualDeviceInfo;

    /// Feed binary data from the decoder.
    fn feed(&mut self, data: &[u8]);

    /// The current framebuffer.
    fn framebuffer(&self) -> &Framebuffer;

    /// Reset to initial state.
    fn reset(&mut self);
}

/// How to create a virtual device.
pub struct VirtualDeviceDef {
    /// Its description.
    pub info: &'static VirtualDeviceInfo,
    /// Creates a fresh instance.
    pub new: &'static (dyn Fn() -> Box<dyn VirtualDevice> + Send + Sync),
}

/// The virtual devices a program knows about.
#[derive(Default)]
pub struct VirtualDeviceRegistry {
    defs: Vec<&'static VirtualDeviceDef>,
}

impl VirtualDeviceRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds virtual devices.
    pub fn register(&mut self, defs: &[&'static VirtualDeviceDef]) {
        self.defs.extend_from_slice(defs);
        self.defs.sort_by_key(|d| d.info.id);
        self.defs.dedup_by_key(|d| d.info.id);
    }

    /// All virtual devices.
    pub fn devices(&self) -> impl Iterator<Item = &'static VirtualDeviceDef> + '_ {
        self.defs.iter().copied()
    }

    /// The virtual device for a decoder, if one exists.
    pub fn for_decoder(&self, decoder_id: &str) -> Option<&'static VirtualDeviceDef> {
        self.defs.iter().copied().find(|d| d.info.decoder_id == decoder_id)
    }
}
