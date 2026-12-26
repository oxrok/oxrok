// No sigrok counterpart: this is a new decoder.

//! Solomon SSD1306 OLED display controller (4-wire SPI): decodes
//! command and data bytes from CS#, CLK, MOSI and DC pins.
//!
//! The DC pin is the 4-wire SPI equivalent of the I2C control byte's
//! D/C# bit: low selects command, high selects GDDRAM data, exactly
//! as in the Linux kernel's `drivers/gpu/drm/solomon/ssd130x-spi.c`.

use crate::core::Result;
use crate::decode::{
    ChannelDesc, Cond, CondKind, Config, Context, Decoder, DecoderDef, DecoderInfo, OptionDesc,
    OptionValue,
};

use super::ssd1306::{ANNOTATIONS, ANNOTATION_ROWS, BINARY, CmdParser};

const CS: usize = 0;
const CLK: usize = 1;
const MOSI: usize = 2;
const DC: usize = 3;

/// The SPI decoder description.
pub static INFO: DecoderInfo = DecoderInfo {
    id: "ssd1306_spi",
    name: "SSD1306 (SPI)",
    longname: "Solomon SSD1306 (4-wire SPI)",
    desc: "Solomon SSD1306 OLED display controller (4-wire SPI).",
    license: "gplv3+",
    inputs: &["logic"],
    outputs: &[],
    tags: &["Display", "IC"],
    channels: &[
        ChannelDesc { id: "cs", name: "CS#", desc: "Chip-select (active low)" },
        ChannelDesc { id: "clk", name: "CLK", desc: "Serial clock" },
        ChannelDesc { id: "mosi", name: "MOSI", desc: "Master out, slave in" },
        ChannelDesc { id: "dc", name: "DC", desc: "Data (high) / Command (low)" },
    ],
    optional_channels: &[],
    options: &[
        OptionDesc {
            id: "width",
            desc: "Display width in pixels",
            default: OptionValue::i(128),
            values: &[],
        },
        OptionDesc {
            id: "height",
            desc: "Display height in pixels",
            default: OptionValue::i(64),
            values: &[],
        },
    ],
    annotations: ANNOTATIONS,
    annotation_rows: ANNOTATION_ROWS,
    binary: BINARY,
    doc: "This decoder reads 4-wire SPI pins (CS#, CLK, MOSI, DC) and\n\
          decodes Solomon SSD1306 OLED display controller commands and\n\
          display data. The DC pin selects command (low) or data (high).\n\n\
          For I2C, use 'ssd1306' instead.",
};

/// The decoder definition for the registry.
pub static DEF: DecoderDef = DecoderDef { info: &INFO, new: &boxed };

fn boxed() -> Box<dyn Decoder> {
    Box::new(Ssd1306Spi::default())
}

/// SSD1306 decoder for 4-wire SPI transport.
pub struct Ssd1306Spi {
    parser: CmdParser,
    accum_byte: u32,
    bits_count: usize,
    byte_ss: u64,
    bit_ss: u64,
    current_bit: i32,
}

impl Default for Ssd1306Spi {
    fn default() -> Self {
        Ssd1306Spi {
            parser: CmdParser::new(),
            accum_byte: 0,
            bits_count: 0,
            byte_ss: 0,
            bit_ss: 0,
            current_bit: -1,
        }
    }
}

impl Ssd1306Spi {
    fn reset_byte(&mut self) {
        self.accum_byte = 0;
        self.bits_count = 0;
        self.current_bit = -1;
    }
}

impl Decoder for Ssd1306Spi {
    fn info(&self) -> &'static DecoderInfo {
        &INFO
    }

    fn start(&mut self, _config: &Config) -> Result<()> {
        self.parser.reset();
        self.reset_byte();
        Ok(())
    }

    fn decode(&mut self, ctx: &mut dyn Context) -> Result<()> {
        self.reset_byte();
        let mut was_data = false;

        loop {
            let pins = ctx.wait(&[&[Cond::pin(CLK, CondKind::Edge)]])?;
            let cs = pins.get(CS);
            let clk = pins.get(CLK);
            let mosi = pins.get(MOSI);
            let dc = pins.get(DC);

            if cs {
                if self.bits_count > 0 {
                    self.parser.flush_data(ctx);
                }
                self.reset_byte();
                continue;
            }

            if clk {
                // Rising edge: sample MOSI.
                self.bit_ss = ctx.samplenum();
                if self.bits_count == 0 {
                    self.byte_ss = ctx.samplenum();
                    was_data = dc;
                }
                self.current_bit = i32::from(mosi);
            }

            if !clk && self.current_bit >= 0 {
                // Falling edge: process the bit.
                self.accum_byte = (self.accum_byte << 1) | self.current_bit as u32;
                self.bits_count += 1;
                self.current_bit = -1;

                if self.bits_count == 8 {
                    let byte = self.accum_byte as u8;
                    let ss = self.byte_ss;
                    let es = ctx.samplenum();

                    if was_data {
                        self.parser.handle_data_byte(byte, ss, es, ctx);
                    } else {
                        self.parser.handle_command_byte(byte, ss, es, ctx);
                    }

                    self.accum_byte = 0;
                    self.bits_count = 0;
                }
            }
        }
    }
}
