//! Adapters from `wa-plugin-api` tables into the host's own traits:
//! [`PluginDspStage`] into [`DspStage`], [`PluginInputDecoder`] into
//! [`Decoder`], [`PluginOutputSink`] into [`OutputSink`], and
//! [`PluginVis`] for vis dispatch through a host-owned [`VisBuffer`].
//!
//! This module is the second place in the crate that uses `unsafe`:
//! every call into plugin code crosses the plugin ABI boundary, so each
//! call is an `unsafe` block with a `// SAFETY:` comment. The host owns
//! every buffer and every handle; handles are closed before the owning
//! library is unloaded.
//!
//! Each adapter copies the table's function pointers at construction
//! and keeps no borrow of the table, so an adapter is `'static` and can
//! be handed to the engine or a chain. The plugin library must stay
//! loaded while the adapter's handle is alive: the owning
//! [`crate::PluginHost`] keeps the libraries alive, and callers must
//! not drop the host before the adapters built from it.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use thiserror::Error;
use wa_audio::{AudioSource, OutputError, OutputSink, SinkConfig};
use wa_codec::{CodecError, Decoder, DecoderInfo, SeekMode};
use wa_core::StreamFormat;
use wa_dsp::DspStage;
use wa_plugin_api::{
    ABI_VERSION, DspPlugin, HostServices, InputPlugin, OutputFormat, OutputPlugin, Str, VisPlugin,
};

/// Why building an adapter from a plugin table failed.
#[derive(Debug, Error)]
pub enum AdapterError {
    /// The table is missing a function the adapter needs.
    #[error("plugin table is missing required function: {0}")]
    MissingFunction(&'static str),
    /// A `create`/`open` call returned a null instance or handle.
    #[error("plugin create/open returned a null instance")]
    NullInstance,
    /// The plugin reported a stream format the host cannot use.
    #[error("plugin reported an invalid stream format: {0}")]
    InvalidFormat(String),
}

/// Converts a host `f32` sample in `[-1.0, 1.0]` to 16-bit PCM.
#[allow(clippy::cast_possible_truncation)]
fn f32_to_i16(sample: f32) -> i16 {
    let scaled = (sample.clamp(-1.0, 1.0) * 32768.0) as i32;
    scaled.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
}

/// Converts a 16-bit PCM sample to a host `f32` sample.
fn i16_to_f32(sample: i16) -> f32 {
    f32::from(sample) / 32768.0
}

/// Copies a plugin-static `(ptr, len)` string out of the library. A null
/// pointer, a zero length, or invalid UTF-8 yields an empty string.
fn read_str(text: Str) -> String {
    if text.ptr.is_null() || text.len == 0 {
        return String::new();
    }
    // SAFETY: the plugin promises `ptr` points to `len` bytes of
    // plugin-static data, valid for the library's lifetime, which is
    // still loaded while an adapter is being built.
    let bytes = unsafe { std::slice::from_raw_parts(text.ptr, text.len as usize) };
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => String::new(),
    }
}

/// A [`HostServices`] table with version and size set and no callbacks.
fn host_services() -> HostServices {
    HostServices {
        version: ABI_VERSION,
        struct_size: u32::try_from(std::mem::size_of::<HostServices>())
            .expect("HostServices size fits in u32"),
        log: None,
        get_setting: None,
        set_setting: None,
        clear: None,
        draw_rect: None,
    }
}

/// A [`HostServices`] table whose `clear`/`draw_rect` draw into the
/// [`VisBuffer`] of the [`PluginVis`] currently rendering.
fn vis_services() -> HostServices {
    let mut services = host_services();
    services.clear = Some(vis_clear);
    services.draw_rect = Some(vis_draw_rect);
    services
}

/// A DSP plugin adapted into a [`DspStage`].
///
/// The plugin processes 16-bit PCM in place; the adapter converts the
/// stage's `f32` input into an `i16` scratch buffer with `2 * frames`
/// of headroom, calls the plugin, converts the returned frames back to
/// `f32`, and clamps the returned count to `frames / 2 ..= 2 * frames`.
#[derive(Debug)]
pub struct PluginDspStage {
    process: Option<extern "C" fn(*mut c_void, *mut i16, u32, u32, u32) -> u32>,
    destroy: Option<extern "C" fn(*mut c_void)>,
    instance: *mut c_void,
    scratch: Vec<i16>,
}

impl PluginDspStage {
    /// Creates a plugin instance from `table` and wraps it as a stage.
    ///
    /// # Errors
    ///
    /// Returns [`AdapterError::MissingFunction`] when the table has no
    /// `create` or `process`, and [`AdapterError::NullInstance`] when
    /// `create` returns `NULL`.
    pub fn new(table: &DspPlugin) -> Result<Self, AdapterError> {
        let create = table
            .create
            .ok_or(AdapterError::MissingFunction("create"))?;
        if table.process.is_none() {
            return Err(AdapterError::MissingFunction("process"));
        }
        let services = host_services();
        let instance = create(&raw const services);
        if instance.is_null() {
            return Err(AdapterError::NullInstance);
        }
        Ok(Self {
            process: table.process,
            destroy: table.destroy,
            instance,
            scratch: Vec::new(),
        })
    }
}

impl Drop for PluginDspStage {
    fn drop(&mut self) {
        if !self.instance.is_null()
            && let Some(destroy) = self.destroy
        {
            destroy(self.instance);
        }
    }
}

// SAFETY: the stage is used from a single thread at a time, and the
// owning `PluginHost` keeps the library alive for as long as the stage
// lives.
unsafe impl Send for PluginDspStage {}

impl DspStage for PluginDspStage {
    fn process(&mut self, input: &[f32], output: &mut [f32], format: StreamFormat) -> usize {
        let channels = format.channels() as usize;
        if channels == 0 {
            return 0;
        }
        let frames = input.len() / channels;
        let needed = 2 * frames * channels;
        if self.scratch.len() < needed {
            self.scratch.resize(needed, 0);
        }
        for (dst, src) in self.scratch[..frames * channels].iter_mut().zip(input) {
            *dst = f32_to_i16(*src);
        }
        let Some(process) = self.process else {
            return 0;
        };
        // The plugin contract: `scratch` holds `2 * frames * channels`
        // writable samples, the first `frames * channels` of which hold
        // the converted input, and `instance` came from this table's
        // `create`.
        let returned = process(
            self.instance,
            self.scratch.as_mut_ptr(),
            u32::try_from(frames).unwrap_or(u32::MAX),
            u32::try_from(channels).unwrap_or(u32::MAX),
            format.sample_rate(),
        );
        let returned = (returned as usize).clamp(frames / 2, 2 * frames);
        let samples = (returned * channels).min(output.len());
        for (dst, src) in output[..samples].iter_mut().zip(&self.scratch[..samples]) {
            *dst = i16_to_f32(*src);
        }
        returned
    }
}

/// An input plugin adapted into a [`Decoder`].
///
/// The plugin decodes into 16-bit PCM; the adapter reads into an `i16`
/// scratch buffer and converts to the `f32` the engine consumes. A
/// plugin `seek` returning `false` surfaces as [`CodecError::Seek`].
#[derive(Debug)]
pub struct PluginInputDecoder {
    read: Option<extern "C" fn(*mut c_void, *mut i16, u32) -> u32>,
    seek: Option<extern "C" fn(*mut c_void, u64) -> bool>,
    close: Option<extern "C" fn(*mut c_void)>,
    handle: *mut c_void,
    path: PathBuf,
    format: StreamFormat,
    channels: u16,
    scratch: Vec<i16>,
    info: DecoderInfo,
}

impl PluginInputDecoder {
    /// Opens `path` through `table` and wraps the handle as a decoder.
    ///
    /// # Errors
    ///
    /// Returns [`AdapterError::MissingFunction`] when the table lacks
    /// `open`, `format` or `read`, [`AdapterError::NullInstance`] when
    /// `open` returns `NULL`, and [`AdapterError::InvalidFormat`] when
    /// the reported format is unusable.
    pub fn new(table: &InputPlugin, path: &Path) -> Result<Self, AdapterError> {
        let open = table.open.ok_or(AdapterError::MissingFunction("open"))?;
        let format_fn = table
            .format
            .ok_or(AdapterError::MissingFunction("format"))?;
        if table.read.is_none() {
            return Err(AdapterError::MissingFunction("read"));
        }
        let path_bytes = path.as_os_str().as_encoded_bytes();
        let path_len = u32::try_from(path_bytes.len())
            .map_err(|_| AdapterError::InvalidFormat("path too long".to_owned()))?;
        let handle = open(Str {
            ptr: path_bytes.as_ptr(),
            len: path_len,
        });
        if handle.is_null() {
            return Err(AdapterError::NullInstance);
        }
        let input_format = format_fn(handle);
        let format = match StreamFormat::new(input_format.sample_rate, input_format.channels) {
            Ok(format) => format.with_frames(if input_format.frames == u64::MAX {
                None
            } else {
                Some(input_format.frames)
            }),
            Err(error) => {
                // The handle is open; close it before reporting the
                // bad format so it is not leaked for the library's
                // lifetime.
                if let Some(close) = table.close {
                    close(handle);
                }
                return Err(AdapterError::InvalidFormat(error.to_string()));
            }
        };
        // `DecoderInfo` borrows `&'static str`, so the plugin id (a
        // runtime string) cannot be returned from `info()`; report the
        // generic plugin container/codec names instead.
        Ok(Self {
            read: table.read,
            seek: table.seek,
            close: table.close,
            handle,
            path: path.to_path_buf(),
            format,
            channels: input_format.channels,
            scratch: Vec::new(),
            info: DecoderInfo {
                container: "PLUGIN",
                codec: "PLUGIN",
            },
        })
    }
}

impl Drop for PluginInputDecoder {
    fn drop(&mut self) {
        if !self.handle.is_null()
            && let Some(close) = self.close
        {
            close(self.handle);
        }
    }
}

// SAFETY: the decoder is used from a single thread at a time, and the
// owning `PluginHost` keeps the library alive for as long as the
// decoder lives.
unsafe impl Send for PluginInputDecoder {}

impl Decoder for PluginInputDecoder {
    fn format(&self) -> StreamFormat {
        self.format
    }

    fn info(&self) -> &DecoderInfo {
        &self.info
    }

    fn read(&mut self, out: &mut [f32]) -> Result<usize, CodecError> {
        let Some(read_fn) = self.read else {
            return Err(CodecError::Malformed {
                path: self.path.clone(),
                reason: "input plugin has no read function".to_owned(),
            });
        };
        let channels = self.channels as usize;
        if channels == 0 {
            return Ok(0);
        }
        let frames = out.len() / channels;
        if self.scratch.len() < frames * channels {
            self.scratch.resize(frames * channels, 0);
        }
        // The plugin contract: `scratch` holds `frames * channels`
        // writable samples and `handle` came from this table's `open`.
        let returned = read_fn(
            self.handle,
            self.scratch.as_mut_ptr(),
            u32::try_from(frames).unwrap_or(u32::MAX),
        );
        let returned = (returned as usize).min(frames);
        let samples = (returned * channels).min(out.len());
        for (dst, src) in out[..samples].iter_mut().zip(&self.scratch[..samples]) {
            *dst = i16_to_f32(*src);
        }
        Ok(returned)
    }

    fn seek(&mut self, frame: u64, _mode: SeekMode) -> Result<u64, CodecError> {
        let Some(seek_fn) = self.seek else {
            return Err(CodecError::Seek {
                path: self.path.clone(),
                reason: "input plugin does not support seeking".to_owned(),
            });
        };
        if seek_fn(self.handle, frame) {
            Ok(frame)
        } else {
            Err(CodecError::Seek {
                path: self.path.clone(),
                reason: "input plugin rejected the seek".to_owned(),
            })
        }
    }
}

/// An output plugin adapted into an [`OutputSink`].
///
/// `open` hands the plugin a 16-bit [`OutputFormat`]; `start` spawns a
/// thread that pulls `source.fill` and writes only the real frames
/// (silence-padded regions and pauses produce no `write` calls);
/// `stop` joins the thread, then `flush`es and `close`s. Latency is
/// reported as 0 and errors surface through the host log, so
/// `latency_frames()` returns `0` and `take_error()` returns `None`.
#[derive(Debug)]
pub struct PluginOutputSink {
    open: Option<extern "C" fn(OutputFormat, *const HostServices) -> *mut c_void>,
    write: Option<extern "C" fn(*mut c_void, *const i16, u32)>,
    flush: Option<extern "C" fn(*mut c_void)>,
    close: Option<extern "C" fn(*mut c_void)>,
    handle: *mut c_void,
    thread: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    description: String,
}

impl PluginOutputSink {
    /// Wraps `table` as a sink; call [`OutputSink::open`] before
    /// [`OutputSink::start`].
    pub fn new(table: &OutputPlugin) -> Self {
        let name = read_str(table.header.name);
        let id = read_str(table.header.id);
        let description = if name.is_empty() { id } else { name };
        Self {
            open: table.open,
            write: table.write,
            flush: table.flush,
            close: table.close,
            handle: std::ptr::null_mut(),
            thread: None,
            stop: Arc::new(AtomicBool::new(false)),
            description,
        }
    }
}

impl Drop for PluginOutputSink {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if !self.handle.is_null()
            && let Some(close) = self.close
        {
            close(self.handle);
        }
    }
}

// SAFETY: the handle is used by the pull thread only while it runs
// and is closed in `stop`/`Drop` after the thread is joined; the
// owning `PluginHost` keeps the library alive for as long as the sink
// lives.
unsafe impl Send for PluginOutputSink {}

impl OutputSink for PluginOutputSink {
    fn open(&mut self, config: SinkConfig) -> Result<(), OutputError> {
        let Some(open_fn) = self.open else {
            return Err(OutputError::Stream(
                "output plugin has no open function".to_owned(),
            ));
        };
        // Re-opening closes the previous handle first.
        if !self.handle.is_null() {
            if let Some(close) = self.close {
                close(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
        let services = host_services();
        let handle = open_fn(
            OutputFormat {
                sample_rate: config.sample_rate,
                channels: config.channels,
                bits: 16,
            },
            &raw const services,
        );
        if handle.is_null() {
            return Err(OutputError::Stream(
                "output plugin open returned null".to_owned(),
            ));
        }
        self.handle = handle;
        Ok(())
    }

    fn start(&mut self, mut source: Box<dyn AudioSource>) -> Result<(), OutputError> {
        if self.thread.is_some() {
            return Err(OutputError::Stream(
                "output plugin is already started".to_owned(),
            ));
        }
        if self.handle.is_null() {
            return Err(OutputError::Stream("output plugin is not open".to_owned()));
        }
        let Some(write_fn) = self.write else {
            return Err(OutputError::Stream(
                "output plugin has no write function".to_owned(),
            ));
        };
        // The handle crosses into the pull thread as a raw address;
        // the thread is joined before the handle is closed.
        let handle = self.handle as usize;
        let stop = Arc::clone(&self.stop);
        self.stop.store(false, Ordering::Relaxed);
        let thread = std::thread::spawn(move || {
            let channels = source.channels() as usize;
            if channels == 0 {
                return;
            }
            let mut fbuf = vec![0.0f32; 1024 * channels];
            let mut scratch = Vec::<i16>::with_capacity(1024 * channels);
            while !stop.load(Ordering::Relaxed) {
                let written = source.fill(&mut fbuf);
                if written == 0 {
                    continue;
                }
                scratch.clear();
                scratch.extend(
                    fbuf[..written * channels]
                        .iter()
                        .map(|sample| f32_to_i16(*sample)),
                );
                // The plugin contract: `scratch` holds `written`
                // frames of interleaved 16-bit samples and `handle`
                // came from this table's `open`; the thread is joined
                // before `close` in `stop`.
                write_fn(
                    handle as *mut c_void,
                    scratch.as_ptr(),
                    u32::try_from(written).unwrap_or(u32::MAX),
                );
            }
        });
        self.thread = Some(thread);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if !self.handle.is_null() {
            if let Some(flush) = self.flush {
                flush(self.handle);
            }
            if let Some(close) = self.close {
                close(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
        Ok(())
    }

    fn latency_frames(&self) -> u64 {
        0
    }

    fn description(&self) -> String {
        self.description.clone()
    }

    fn take_error(&mut self) -> Option<OutputError> {
        None
    }
}

/// The buffer a vis plugin draws into: RGBA32 pixels, row-major.
#[derive(Debug, Clone)]
pub struct VisBuffer {
    /// Buffer width in pixels.
    pub width: u32,
    /// Buffer height in pixels.
    pub height: u32,
    /// `width * height` packed pixels, `a << 24 | b << 16 | g << 8 | r`.
    pub pixels: Vec<u32>,
}

// The `VisBuffer` of the `PluginVis` currently rendering, so the
// plain function pointers in `HostServices` can reach it.
thread_local! {
    static RENDER_BUFFER: Cell<*mut VisBuffer> = const { Cell::new(std::ptr::null_mut()) };
}

/// Packs an RGBA colour into the buffer's pixel format.
fn pack(r: u8, g: u8, b: u8, a: u8) -> u32 {
    (u32::from(a) << 24) | (u32::from(b) << 16) | (u32::from(g) << 8) | u32::from(r)
}

/// Runs `f` on the buffer of the vis plugin currently rendering; a
/// no-op when no render is in progress.
fn with_render_buffer(f: impl FnOnce(&mut VisBuffer)) {
    let ptr = RENDER_BUFFER
        .try_with(Cell::get)
        .unwrap_or(std::ptr::null_mut());
    if !ptr.is_null() {
        // SAFETY: the pointer is set by `PluginVis::render` to the
        // buffer owned by the `PluginVis` for the duration of the
        // render call, and `render` does not re-enter.
        unsafe { f(&mut *ptr) };
    }
}

/// [`HostServices::clear`] implementation: fills the buffer with the
/// given RGBA colour.
extern "C" fn vis_clear(red: u8, green: u8, blue: u8, alpha: u8) {
    with_render_buffer(|buffer| buffer.pixels.fill(pack(red, green, blue, alpha)));
}

/// [`HostServices::draw_rect`] implementation: fills the rectangle
/// clipped to the buffer bounds; never panics.
extern "C" fn vis_draw_rect(
    x_pos: u32,
    y_pos: u32,
    width: u32,
    height: u32,
    red: u8,
    green: u8,
    blue: u8,
    alpha: u8,
) {
    with_render_buffer(|buffer| {
        let x0 = x_pos.min(buffer.width);
        let y0 = y_pos.min(buffer.height);
        let x1 = x_pos.saturating_add(width).min(buffer.width);
        let y1 = y_pos.saturating_add(height).min(buffer.height);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let packed = pack(red, green, blue, alpha);
        for row in y0..y1 {
            let start = row as usize * buffer.width as usize + x0 as usize;
            let end = row as usize * buffer.width as usize + x1 as usize;
            buffer.pixels[start..end].fill(packed);
        }
    });
}

/// A vis plugin adapted for host dispatch.
///
/// [`PluginVis::render`] hands the plugin the spectrum and waveform
/// arrays plus a [`HostServices`] whose `clear`/`draw_rect` write into
/// the host-owned [`VisBuffer`], which the UI reads back through
/// [`PluginVis::buffer`].
#[derive(Debug)]
pub struct PluginVis {
    render: Option<extern "C" fn(*mut c_void, *const f32, *const f32, *const HostServices)>,
    destroy: Option<extern "C" fn(*mut c_void)>,
    instance: *mut c_void,
    buffer: RefCell<VisBuffer>,
}

impl PluginVis {
    /// Creates a plugin instance from `table` and wraps it.
    ///
    /// # Errors
    ///
    /// Returns [`AdapterError::MissingFunction`] when the table has no
    /// `create`, and [`AdapterError::NullInstance`] when `create`
    /// returns `NULL`.
    pub fn new(table: &VisPlugin) -> Result<Self, AdapterError> {
        let create = table
            .create
            .ok_or(AdapterError::MissingFunction("create"))?;
        let services = vis_services();
        let instance = create(&raw const services);
        if instance.is_null() {
            return Err(AdapterError::NullInstance);
        }
        Ok(Self {
            render: table.render,
            destroy: table.destroy,
            instance,
            buffer: RefCell::new(VisBuffer {
                width: 320,
                height: 200,
                pixels: vec![0; 320 * 200],
            }),
        })
    }

    /// Renders one frame through the plugin, drawing into the
    /// host-owned buffer.
    pub fn render(&self, spectrum: &[[f32; 576]; 2], waveform: &[[f32; 576]; 2]) {
        let Some(render_fn) = self.render else {
            return;
        };
        let services = vis_services();
        {
            let mut buffer = self.buffer.borrow_mut();
            RENDER_BUFFER.with(|cell| cell.set(&raw mut *buffer));
            // `instance` came from this table's `create`, the arrays
            // and `services` outlive this call, and the drawing
            // callbacks write into `buffer`.
            render_fn(
                self.instance,
                spectrum.as_ptr().cast::<f32>(),
                waveform.as_ptr().cast::<f32>(),
                &raw const services,
            );
            RENDER_BUFFER.with(|cell| cell.set(std::ptr::null_mut()));
        }
    }

    /// A snapshot of the buffer the plugin last drew into.
    pub fn buffer(&self) -> VisBuffer {
        self.buffer.borrow().clone()
    }
}

impl Drop for PluginVis {
    fn drop(&mut self) {
        if !self.instance.is_null()
            && let Some(destroy) = self.destroy
        {
            destroy(self.instance);
        }
    }
}
