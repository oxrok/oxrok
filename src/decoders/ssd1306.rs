// No sigrok counterpart: this is a new decoder.

//! Solomon SSD1306 OLED display controller: shared command parser and
//! I2C transport decoder.
//!
//! The command set and register layout follow the SSD1306 datasheet
//! and the Linux kernel's `drivers/gpu/drm/solomon/ssd130x.c`.
//!
//! Two decoders share the command parser:
//! - `ssd1306` stacks on the I2C decoder (control byte carries D/C#).
//! - `ssd1306_spi` reads 4-wire SPI pins directly (DC pin carries D/C#).

use crate::core::{Error, Result};
use crate::decode::{
    AnnClass, AnnRow, BinClass, Config, Context, Decoder, DecoderDef, DecoderInfo, Item,
    OptionDesc, OptionValue,
};

// Annotation class indices, shared by both transports.
pub(super) const ANN_CONTROL: usize = 0;
pub(super) const ANN_CMD: usize = 1;
pub(super) const ANN_CMD_DESC: usize = 2;
pub(super) const ANN_DATA: usize = 3;
pub(super) const ANN_WARNINGS: usize = 4;

// SSD1306 I2C addresses (7-bit, shifted).
const ADDR_3C: i64 = 0x3C;
const ADDR_3D: i64 = 0x3D;

// Addressing modes.
pub(super) const ADDR_MODE_HORIZONTAL: u8 = 0x00;
pub(super) const ADDR_MODE_VERTICAL: u8 = 0x01;
pub(super) const ADDR_MODE_PAGE: u8 = 0x02;

// ── Shared annotation definitions ──────────────────────────────────

pub(super) const ANNOTATIONS: &[AnnClass] = &[
    AnnClass { id: "control", desc: "Control byte" },
    AnnClass { id: "command", desc: "Command" },
    AnnClass { id: "description", desc: "Command description" },
    AnnClass { id: "data", desc: "Display data" },
    AnnClass { id: "warnings", desc: "Warnings" },
];

pub(super) const ANNOTATION_ROWS: &[AnnRow] = &[
    AnnRow { id: "control", desc: "Control", classes: &[ANN_CONTROL] },
    AnnRow { id: "commands", desc: "Commands", classes: &[ANN_CMD, ANN_DATA] },
    AnnRow { id: "description", desc: "Description", classes: &[ANN_CMD_DESC] },
    AnnRow { id: "warnings", desc: "Warnings", classes: &[ANN_WARNINGS] },
];

pub(super) const BINARY: &[BinClass] = &[BinClass { id: "gddram", desc: "Display data (GDDRAM)" }];

// ── Command tables ─────────────────────────────────────────────────

/// Number of parameter bytes a command expects.
#[allow(clippy::match_same_arms)]
pub(super) fn cmd_param_count(opcode: u8) -> usize {
    match opcode {
        // Fundamental
        0x81 => 1, // Set Contrast
        0xA4 | 0xA5 => 0, // Entire Display ON (resume/force)
        0xA6 | 0xA7 => 0, // Normal/Inverse Display
        0xAE | 0xAF => 0, // Display OFF/ON

        // Scrolling
        0x26 | 0x27 => 6, // Continuous Horizontal Scroll
        0x29 | 0x2A => 5, // Continuous Vertical and Horizontal Scroll
        0x2E => 0,        // Deactivate Scroll
        0x2F => 0,        // Activate Scroll
        0xA3 => 2,        // Set Vertical Scroll Area

        // Addressing
        0x00..=0x0F => 0, // Set Lower Column Start (page mode)
        0x10..=0x1F => 0, // Set Higher Column Start (page mode)
        0x20 => 1,        // Set Memory Addressing Mode
        0x21 => 2,        // Set Column Address
        0x22 => 2,        // Set Page Address
        0xB0..=0xB7 => 0, // Set Page Start Address (page mode)

        // Hardware configuration
        0x40..=0x7F => 0, // Set Display Start Line
        0xA0 | 0xA1 => 0, // Set Segment Re-map
        0xA8 => 1,        // Set Multiplex Ratio
        0xC0 | 0xC8 => 0, // Set COM Output Scan Direction
        0xD3 => 1,        // Set Display Offset
        0xDA => 1,        // Set COM Pins Hardware Configuration

        // Timing & driving
        0xD5 => 1, // Set Display Clock Divide Ratio / Oscillator Frequency
        0xD9 => 1, // Set Pre-charge Period
        0xDB => 1, // Set VCOMH Deselect Level
        0x8D => 1, // Charge Pump Setting

        0xE3 => 0, // NOP

        _ => 0,
    }
}

/// Human-readable description of a command.
pub(super) fn cmd_name(opcode: u8) -> &'static str {
    match opcode {
        0x81 => "Set Contrast",
        0xA4 => "Entire Display ON (resume)",
        0xA5 => "Entire Display ON (force)",
        0xA6 => "Normal Display",
        0xA7 => "Inverse Display",
        0xAE => "Display OFF",
        0xAF => "Display ON",

        0x26 => "Right Horizontal Scroll",
        0x27 => "Left Horizontal Scroll",
        0x29 => "Vertical and Right Horizontal Scroll",
        0x2A => "Vertical and Left Horizontal Scroll",
        0x2E => "Deactivate Scroll",
        0x2F => "Activate Scroll",
        0xA3 => "Set Vertical Scroll Area",

        0x00..=0x0F => "Set Lower Column Start Address",
        0x10..=0x1F => "Set Higher Column Start Address",
        0x20 => "Set Memory Addressing Mode",
        0x21 => "Set Column Address",
        0x22 => "Set Page Address",
        0xB0..=0xB7 => "Set Page Start Address",

        0x40..=0x7F => "Set Display Start Line",
        0xA0 => "Set Segment Re-map (normal)",
        0xA1 => "Set Segment Re-map (remapped)",
        0xA8 => "Set Multiplex Ratio",
        0xC0 => "Set COM Scan Direction (normal)",
        0xC8 => "Set COM Scan Direction (remapped)",
        0xD3 => "Set Display Offset",
        0xDA => "Set COM Pins Configuration",

        0xD5 => "Set Clock Divide / Oscillator Freq",
        0xD9 => "Set Pre-charge Period",
        0xDB => "Set VCOMH Deselect Level",
        0x8D => "Charge Pump Setting",

        0xE3 => "NOP",

        _ => "Unknown command",
    }
}

/// Format a command and its parameters into annotation texts (long,
/// medium, short).
#[allow(clippy::too_many_lines)]
pub(super) fn cmd_texts(opcode: u8, params: &[u8]) -> Vec<String> {
    let name = cmd_name(opcode);
    match opcode {
        0x81 => {
            let v = params.first().copied().unwrap_or(0);
            vec![
                format!("{name}: 0x{v:02X} ({v})"),
                format!("Contrast: 0x{v:02X}"),
                format!("C:{v:02X}"),
            ]
        }
        0x20 => {
            let mode = params.first().copied().unwrap_or(0);
            let mode_name = match mode {
                ADDR_MODE_HORIZONTAL => "Horizontal",
                ADDR_MODE_VERTICAL => "Vertical",
                ADDR_MODE_PAGE => "Page",
                _ => "Unknown",
            };
            vec![
                format!("{name}: {mode_name}"),
                format!("Addr Mode: {mode_name}"),
                format!("AM:{mode_name}"),
            ]
        }
        0x21 => {
            let start = params.first().copied().unwrap_or(0);
            let end = params.get(1).copied().unwrap_or(127);
            vec![
                format!("{name}: {start}..{end}"),
                format!("Col: {start}..{end}"),
                format!("C:{start}..{end}"),
            ]
        }
        0x22 => {
            let start = params.first().copied().unwrap_or(0);
            let end = params.get(1).copied().unwrap_or(7);
            vec![
                format!("{name}: {start}..{end}"),
                format!("Page: {start}..{end}"),
                format!("P:{start}..{end}"),
            ]
        }
        0xA8 => {
            let v = params.first().copied().unwrap_or(63);
            vec![
                format!("{name}: {}", v + 1),
                format!("Mux: {}", v + 1),
                format!("M:{}", v + 1),
            ]
        }
        0xD3 => {
            let v = params.first().copied().unwrap_or(0);
            vec![
                format!("{name}: {v}"),
                format!("Offset: {v}"),
                format!("O:{v}"),
            ]
        }
        0xD5 => {
            let v = params.first().copied().unwrap_or(0x80);
            let div = (v & 0x0F) + 1;
            let freq = v >> 4;
            vec![
                format!("{name}: div={div}, freq={freq}"),
                format!("Clk: div={div} f={freq}"),
                format!("Clk:{div}/{freq}"),
            ]
        }
        0xD9 => {
            let v = params.first().copied().unwrap_or(0x22);
            let p1 = v & 0x0F;
            let p2 = v >> 4;
            vec![
                format!("{name}: phase1={p1}, phase2={p2}"),
                format!("Precharge: {p1}/{p2}"),
                format!("PC:{p1}/{p2}"),
            ]
        }
        0xDA => {
            let v = params.first().copied().unwrap_or(0x12);
            let seq = if v & 0x10 != 0 { "alternative" } else { "sequential" };
            let lr = if v & 0x20 != 0 { "enabled" } else { "disabled" };
            vec![
                format!("{name}: {seq}, LR remap {lr}"),
                format!("COM pins: {seq}"),
                format!("CP:{seq}"),
            ]
        }
        0xDB => {
            let v = params.first().copied().unwrap_or(0x20);
            let level = match v {
                0x00 => "~0.65 Vcc",
                0x20 => "~0.77 Vcc",
                0x30 => "~0.83 Vcc",
                _ => "unknown",
            };
            vec![
                format!("{name}: {level}"),
                format!("VCOMH: {level}"),
                format!("VH:{level}"),
            ]
        }
        0x8D => {
            let v = params.first().copied().unwrap_or(0x10);
            let en = if v & 0x04 != 0 { "enabled" } else { "disabled" };
            vec![
                format!("{name}: {en}"),
                format!("Charge Pump: {en}"),
                format!("CP:{en}"),
            ]
        }
        0x40..=0x7F => {
            let line = opcode & 0x3F;
            vec![
                format!("{name}: {line}"),
                format!("Start Line: {line}"),
                format!("SL:{line}"),
            ]
        }
        0x00..=0x0F => {
            let v = opcode & 0x0F;
            vec![
                format!("{name}: 0x{v:X}"),
                format!("Low Col: 0x{v:X}"),
                format!("LC:{v:X}"),
            ]
        }
        0x10..=0x1F => {
            let v = opcode & 0x0F;
            vec![
                format!("{name}: 0x{v:X}"),
                format!("High Col: 0x{v:X}"),
                format!("HC:{v:X}"),
            ]
        }
        0xB0..=0xB7 => {
            let page = opcode & 0x07;
            vec![
                format!("{name}: {page}"),
                format!("Page: {page}"),
                format!("P:{page}"),
            ]
        }
        _ => {
            vec![name.to_owned(), format!("{opcode:02X}")]
        }
    }
}

// ── Shared command parser ──────────────────────────────────────────

/// Transport-agnostic SSD1306 command and data parser.
///
/// Both the I2C and SPI decoder front-ends create one of these and
/// feed it bytes with a D/C# indication. It emits annotations and
/// binary output through the `Context`.
pub(super) struct CmdParser {
    pub(super) cmd_opcode: u8,
    pub(super) cmd_params: Vec<u8>,
    pub(super) cmd_expected: usize,
    pub(super) desc_ss: u64,
    pub(super) desc_es: u64,

    pub(super) data_buf: Vec<u8>,
    pub(super) data_ss: u64,
    pub(super) data_es: u64,

    pub(super) addr_mode: u8,
}

impl CmdParser {
    pub(super) fn new() -> Self {
        CmdParser {
            cmd_opcode: 0,
            cmd_params: Vec::new(),
            cmd_expected: 0,
            desc_ss: 0,
            desc_es: 0,
            data_buf: Vec::new(),
            data_ss: 0,
            data_es: 0,
            addr_mode: ADDR_MODE_PAGE,
        }
    }

    pub(super) fn reset(&mut self) {
        self.cmd_params.clear();
        self.cmd_expected = 0;
        self.data_buf.clear();
        self.addr_mode = ADDR_MODE_PAGE;
    }

    pub(super) fn flush_data(&mut self, ctx: &mut dyn Context) {
        if self.data_buf.is_empty() {
            return;
        }
        let n = self.data_buf.len();
        ctx.put_ann(
            self.data_ss,
            self.data_es,
            ANN_CMD_DESC,
            vec![
                format!("GDDRAM write: {n} bytes"),
                format!("GDDRAM: {n}B"),
                format!("{n}B"),
            ],
        );
        ctx.put_binary(self.data_ss, self.data_es, 0, std::mem::take(&mut self.data_buf));
    }

    pub(super) fn handle_command_byte(
        &mut self,
        byte: u8,
        ss: u64,
        es: u64,
        ctx: &mut dyn Context,
    ) {
        if self.cmd_expected > 0 {
            self.cmd_params.push(byte);
            self.desc_es = es;
            ctx.put_ann(
                ss,
                es,
                ANN_CMD,
                vec![format!("Param: 0x{byte:02X}"), format!("0x{byte:02X}"), format!("{byte:02X}")],
            );
            self.cmd_expected -= 1;
            if self.cmd_expected == 0 {
                self.update_state();
                self.emit_command(ctx);
            }
            return;
        }

        self.cmd_opcode = byte;
        self.cmd_params.clear();
        self.cmd_expected = cmd_param_count(byte);
        self.desc_ss = ss;
        self.desc_es = es;

        ctx.put_ann(
            ss,
            es,
            ANN_CMD,
            vec![
                format!("Cmd: 0x{byte:02X} ({})", cmd_name(byte)),
                format!("0x{byte:02X}"),
                format!("{byte:02X}"),
            ],
        );

        if self.cmd_expected == 0 {
            self.update_state();
            self.emit_command(ctx);
        }
    }

    pub(super) fn handle_data_byte(&mut self, byte: u8, ss: u64, es: u64, ctx: &mut dyn Context) {
        if self.data_buf.is_empty() {
            self.data_ss = ss;
        }
        self.data_es = es;
        self.data_buf.push(byte);

        ctx.put_ann(ss, es, ANN_DATA, vec![format!("0x{byte:02X}"), format!("{byte:02X}")]);
    }

    fn emit_command(&mut self, ctx: &mut dyn Context) {
        let texts = cmd_texts(self.cmd_opcode, &self.cmd_params);
        ctx.put_ann(self.desc_ss, self.desc_es, ANN_CMD_DESC, texts);
    }

    fn update_state(&mut self) {
        if self.cmd_opcode == 0x20
            && let Some(&mode) = self.cmd_params.first()
            && mode <= 2
        {
            self.addr_mode = mode;
        }
    }
}

// ── I2C transport decoder ──────────────────────────────────────────

/// The I2C decoder description.
pub static INFO: DecoderInfo = DecoderInfo {
    id: "ssd1306",
    name: "SSD1306",
    longname: "Solomon SSD1306 (I2C)",
    desc: "Solomon SSD1306 OLED display controller (I2C).",
    license: "gplv3+",
    inputs: &["i2c"],
    outputs: &[],
    tags: &["Display", "IC"],
    channels: &[],
    optional_channels: &[],
    options: &[
        OptionDesc {
            id: "address",
            desc: "I2C target address (shifted)",
            default: OptionValue::i(ADDR_3C),
            values: &[OptionValue::i(ADDR_3C), OptionValue::i(ADDR_3D)],
        },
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
    doc: "This decoder stacks on top of the 'i2c' PD and decodes\n\
          Solomon SSD1306 OLED display controller commands and display\n\
          data over I2C. Display data is emitted as binary output for\n\
          framebuffer reconstruction.\n\n\
          For 4-wire SPI, use 'ssd1306_spi' instead.",
};

/// The decoder definition for the registry.
pub static DEF: DecoderDef = DecoderDef { info: &INFO, new: &boxed };

fn boxed() -> Box<dyn Decoder> {
    Box::new(Ssd1306::default())
}

/// An I2C packet is `[<ptype>, <pdata>]`.
fn split_packet(item: &Item) -> Result<(&str, &Item)> {
    let Item::List(parts) = item else {
        return Err(Error::device("ssd1306: expected an I2C packet"));
    };
    if parts.len() != 2 {
        return Err(Error::device("ssd1306: expected a two element I2C packet"));
    }
    let Item::Str(cmd) = &parts[0] else {
        return Err(Error::device("ssd1306: packet type is not a string"));
    };
    Ok((cmd.as_str(), &parts[1]))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    GotAddress,
    Command,
    Data,
}

/// SSD1306 decoder for I2C transport.
pub struct Ssd1306 {
    target_addr: i64,
    phase: Phase,
    parser: CmdParser,
}

impl Default for Ssd1306 {
    fn default() -> Self {
        Ssd1306 {
            target_addr: ADDR_3C,
            phase: Phase::Idle,
            parser: CmdParser::new(),
        }
    }
}

impl Decoder for Ssd1306 {
    fn info(&self) -> &'static DecoderInfo {
        &INFO
    }

    fn start(&mut self, config: &Config) -> Result<()> {
        self.target_addr = config.int("address", ADDR_3C);
        self.phase = Phase::Idle;
        self.parser.reset();
        Ok(())
    }

    fn decode(&mut self, _ctx: &mut dyn Context) -> Result<()> {
        Err(Error::not_supported("ssd1306 takes an i2c decoder as input"))
    }

    fn decode_item(&mut self, ss: u64, es: u64, item: &Item, ctx: &mut dyn Context) -> Result<()> {
        let (cmd, data) = split_packet(item)?;

        match cmd {
            "START" | "START REPEAT" => {
                self.parser.flush_data(ctx);
                self.phase = Phase::Idle;
                self.parser.cmd_params.clear();
                self.parser.cmd_expected = 0;
            }
            "ADDRESS WRITE" => {
                let Item::Int(addr) = data else { return Ok(()) };
                if *addr != self.target_addr {
                    self.phase = Phase::Idle;
                    return Ok(());
                }
                self.phase = Phase::GotAddress;
            }
            "ADDRESS READ" => {
                self.phase = Phase::Idle;
            }
            "DATA WRITE" => {
                let Item::Int(byte_val) = data else { return Ok(()) };
                let byte = *byte_val as u8;
                match self.phase {
                    Phase::GotAddress => {
                        // First byte after address is the control byte.
                        let is_data = byte & 0x40 != 0;
                        let dc = if is_data { "Data" } else { "Command" };
                        let co = if byte & 0x80 != 0 { "Co=1" } else { "Co=0" };
                        ctx.put_ann(
                            ss,
                            es,
                            ANN_CONTROL,
                            vec![
                                format!("Control: {dc} ({co})"),
                                format!("Ctrl: {dc}"),
                                dc.to_owned(),
                                if is_data { "D" } else { "C" }.to_owned(),
                            ],
                        );
                        if is_data {
                            self.parser.flush_data(ctx);
                            self.phase = Phase::Data;
                        } else {
                            self.phase = Phase::Command;
                            self.parser.cmd_params.clear();
                            self.parser.cmd_expected = 0;
                        }
                    }
                    Phase::Command => {
                        self.parser.handle_command_byte(byte, ss, es, ctx);
                    }
                    Phase::Data => {
                        self.parser.handle_data_byte(byte, ss, es, ctx);
                    }
                    Phase::Idle => {}
                }
            }
            "STOP" => {
                self.parser.flush_data(ctx);
                self.phase = Phase::Idle;
            }
            _ => {}
        }

        Ok(())
    }
}
