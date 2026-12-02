//! NOAT Android JNI boundary and native surface integration.
//!
//! This crate is the JNI boundary between the Kotlin Android shell and
//! the Rust engine. It receives explicit lifecycle events and the native
//! surface handle from Kotlin, and owns the bridge to noat-render and
//! noat-core.
//!
//! Kotlin remains responsible for:
//! - SurfaceView lifecycle
//! - InputMethodManager, InputConnection, EditorInfo
//! - Android window focus, surface availability and destruction
//!
//! This crate does NOT use winit or any window-management framework.
//!
//! JNI contract (matches `app/src/main/kotlin/com/example/noat/PaperLib.kt`):
//! All functions use the standard JNI naming convention
//! `Java_com_example_noat_PaperLib_<method>` and are exported with
//! `#[unsafe(no_mangle)]`.
//!
//! Platform note: All `ndk_sys` / `raw_window_handle` usage is cfg-gated
//! behind `target_os = "android"`. On non-Android targets (host CI), the
//! crate compiles with stub implementations so `cargo check` and
//! `cargo test` pass without the Android NDK.
//
//! JNI entry points intentionally dereference raw pointers (JNIEnv, jobject,
//! etc.) as required by the JNI ABI contract.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

#[cfg(target_os = "android")]
use ndk_sys as ndk;

#[cfg(target_os = "android")]
use raw_window_handle::AndroidNdkWindowHandle;

use noat_core::{Document, DocumentError};
use noat_font::{AtlasGlyph, bake_sdf_atlas};
use noat_render::SdfGlyphInstance as RenderSdfGlyphInstance;
use noat_render::{RenderError, Renderer, RendererConfig};
use noat_shaping::{Direction, Script, shape_text};
use once_cell::sync::Lazy;
use std::sync::Mutex;
use thiserror::Error;

// ---------------------------------------------------------------------------
// Platform abstraction for the native window handle
// ---------------------------------------------------------------------------

/// Opaque native window pointer type.
///
/// On Android this is `*mut ndk_sys::ANativeWindow`; on other targets it
/// is `*mut c_void` so the crate compiles on host CI runners.
#[cfg(target_os = "android")]
pub type NativeWindowPtr = ndk::ANativeWindow;

#[cfg(not(target_os = "android"))]
pub type NativeWindowPtr = std::ffi::c_void;

/// Native window pointer wrapped to be Send + Sync.
///
/// All JNI calls originate from the Android UI thread (per PaperLib.kt
/// thread-safety contract), so this wrapper is safe: the pointer is only
/// ever accessed from that one thread.
pub struct NativeWindow(*mut NativeWindowPtr);

unsafe impl Send for NativeWindow {}
unsafe impl Sync for NativeWindow {}

/// Global native render state. Kotlin calls are stateless, so all JNI
/// functions operate on this single shared instance.
static RENDER_STATE: Lazy<Mutex<Option<NativeRenderState>>> = Lazy::new(|| Mutex::new(None));

/// Android AAssetManager configured by Kotlin via `paperSetAssetManager`.
///
/// Stored independently of the render state so it survives renderer
/// initialization, surface recreation, and shutdown. Kotlin may call
/// `paperSetAssetManager` before the renderer exists; the stored manager
/// is picked up by `init_renderer`/`init_document` when native state is
/// created.
///
/// The pointer is obtained via `AAssetManager_fromJava` and remains valid
/// for the lifetime of the Java `AssetManager` object (the Activity's
/// `assets`, which lives for the app process lifetime). We do NOT retain
/// the Java jobject itself, only the converted native pointer.
static ASSET_MANAGER: Lazy<Mutex<Option<AssetManagerPtr>>> =
    Lazy::new(|| Mutex::new(None));

/// Android AAssetManager pointer wrapped to be Send + Sync.
///
/// Stored as a raw `*mut c_void` so the type is usable on host CI runners
/// without the Android NDK. On Android this points to an `AAssetManager`
/// obtained via `AAssetManager_fromJava()`.
pub struct AssetManagerPtr(*mut std::ffi::c_void);

unsafe impl Send for AssetManagerPtr {}
unsafe impl Sync for AssetManagerPtr {}
#[derive(Default)]
pub struct NativeRenderState {
    pub renderer: Option<Renderer>,
    pub document: Option<Document>,
    /// Retained ANativeWindow reference. Released only when the renderer
    /// is shut down (after the wgpu Surface is dropped).
    pub window: Option<NativeWindow>,
    /// GPU instance buffer for SDF glyph rendering (pending upload).
    pub instances: Vec<RenderSdfGlyphInstance>,
    /// Android AAssetManager for loading font assets.
    pub asset_manager: Option<AssetManagerPtr>,
    /// Baked SDF atlas texture (uploaded to GPU).
    pub atlas_texture: Option<wgpu::Texture>,
    /// Atlas texture view for sampling.
    pub atlas_view: Option<wgpu::TextureView>,
    /// Atlas sampler for glyph sampling.
    pub atlas_sampler: Option<wgpu::Sampler>,
    /// Atlas dimensions in pixels.
    pub atlas_width: u32,
    pub atlas_height: u32,
    /// Raw RGBA8 atlas data, held between prepare and set calls.
    pub atlas_data: Option<Vec<u8>>,
    /// Baked glyph entries from the atlas (maps glyph_id to atlas rect + UVs).
    pub atlas_entries: Vec<noat_font::AtlasGlyph>,
}

impl NativeRenderState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn renderer(&self) -> Option<&Renderer> {
        self.renderer.as_ref()
    }

    pub fn document(&self) -> Option<&Document> {
        self.document.as_ref()
    }
}

/// Errors from Android/JNI operations.
#[derive(Debug, Error)]
pub enum AndroidError {
    #[error("JNI error: {0}")]
    Jni(String),
    #[error("invalid surface handle")]
    InvalidSurfaceHandle,
    #[error("document error: {0}")]
    Document(#[from] DocumentError),
    #[error("render error: {0}")]
    Render(#[from] noat_render::RenderError),
    #[error("Unicode error: {0}")]
    Unicode(#[from] noat_unicode::UnicodeError),
}

/// Lock the global render state.
fn lock_state() -> Result<std::sync::MutexGuard<'static, Option<NativeRenderState>>, AndroidError> {
    RENDER_STATE
        .lock()
        .map_err(|e| AndroidError::Jni(format!("render state lock poisoned: {e}")))
}

/// Platform-specific surface creation from a native window.
///
/// On Android this creates a wgpu Surface from an ANativeWindow via
/// `raw_window_handle`. On other targets it returns an error because
/// there is no Android surface to create from.
#[cfg(target_os = "android")]
unsafe fn create_surface_from_window(
    instance: &wgpu::Instance,
    window: *mut ndk::ANativeWindow,
    _width: u32,
    _height: u32,
) -> Result<(wgpu::Surface<'static>, *mut ndk::ANativeWindow), AndroidError> {
    // Build Android raw window handle from the ANativeWindow pointer.
    let raw_window_handle = AndroidNdkWindowHandle::new(
        std::ptr::NonNull::new(window as *mut std::ffi::c_void).unwrap(),
    )
    .into();

    let surface_target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: None,
        raw_window_handle,
    };

    // Create surface from the Android window handle.
    let surface = unsafe { instance.create_surface_unsafe(surface_target) }
        .map_err(|e| AndroidError::Jni(format!("create surface: {e:?}")))?;

    Ok((surface, window))
}

/// Platform-specific surface creation stub for non-Android targets.
#[cfg(not(target_os = "android"))]
unsafe fn create_surface_from_window(
    _instance: &wgpu::Instance,
    _window: *mut std::ffi::c_void,
    _width: u32,
    _height: u32,
) -> Result<(wgpu::Surface<'static>, *mut std::ffi::c_void), AndroidError> {
    Err(AndroidError::InvalidSurfaceHandle)
}

/// Platform-specific window release.
#[cfg(target_os = "android")]
unsafe fn release_native_window(window: *mut ndk::ANativeWindow) {
    unsafe {
        ndk::ANativeWindow_release(window);
    }
}

/// Platform-specific window release stub for non-Android targets.
#[cfg(not(target_os = "android"))]
unsafe fn release_native_window(_window: *mut std::ffi::c_void) {
    // No-op on non-Android targets.
}

/// Platform-specific ANativeWindow extraction from a Java Surface.
#[cfg(target_os = "android")]
unsafe fn window_from_surface(
    env: *mut jni::sys::JNIEnv,
    surface: jni::sys::jobject,
) -> *mut ndk::ANativeWindow {
    unsafe { ndk::ANativeWindow_fromSurface(env as *mut _, surface) }
}

/// Platform-specific window dimension queries.
#[cfg(target_os = "android")]
unsafe fn window_dimensions(window: *mut ndk::ANativeWindow) -> (u32, u32) {
    unsafe {
        (
            ndk::ANativeWindow_getWidth(window) as u32,
            ndk::ANativeWindow_getHeight(window) as u32,
        )
    }
}

/// Load a font asset from the Android asset manager.
///
/// Returns the raw font bytes, or None if the asset cannot be opened.
#[cfg(target_os = "android")]
unsafe fn load_font_asset(
    asset_manager: *mut std::ffi::c_void,
    font_name: &str,
) -> Option<Vec<u8>> {
    let am = asset_manager as *mut ndk::AAssetManager;
    if am.is_null() {
        return None;
    }
    let font_name_c = std::ffi::CString::new(font_name).ok()?;
    let asset = unsafe {
        ndk::AAssetManager_open(
            am,
            font_name_c.as_ptr(),
            ndk::AASSET_MODE_BUFFER as i32,
        )
    };
    if asset.is_null() {
        return None;
    }
    let len = unsafe { ndk::AAsset_getLength(asset) } as usize;
    let buf = unsafe { ndk::AAsset_getBuffer(asset) };
    if buf.is_null() {
        unsafe { ndk::AAsset_close(asset) };
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(buf as *const u8, len) };
    let data = slice.to_vec();
    unsafe { ndk::AAsset_close(asset) };
    Some(data)
}

#[cfg(not(target_os = "android"))]
unsafe fn load_font_asset(
    _asset_manager: *mut std::ffi::c_void,
    _font_name: &str,
) -> Option<Vec<u8>> {
    None
}

/// Map a Kotlin script string to noat_shaping::Script.
fn script_from_kotlin(s: &str) -> Script {
    match s {
        "Latn" | "latin" => Script::Latin,
        "Mymr" | "myanmar" => Script::Myanmar,
        "Zyyy" | "common" => Script::Common,
        _ => Script::Unknown,
    }
}

/// Map a Kotlin direction string to noat_shaping::Direction.
fn direction_from_kotlin(s: &str) -> Direction {
    match s {
        "ltr" => Direction::Ltr,
        "rtl" => Direction::Rtl,
        _ => Direction::Ltr,
    }
}

/// Read a Java IntArray into a Vec<i32>.
///
/// Returns None if the array is null or empty.
#[cfg(target_os = "android")]
fn read_int_array(env: *mut jni::sys::JNIEnv, array: jni::sys::jintArray) -> Option<Vec<i32>> {
    if array.is_null() {
        return None;
    }
    let functions = unsafe { &*(*env) };
    let get_array_length = unsafe { functions.v1_4.GetArrayLength };
    let len = unsafe { get_array_length(env, array as jni::sys::jarray) } as usize;
    if len == 0 {
        return Some(Vec::new());
    }
    let mut elements: Vec<i32> = vec![0; len];
    let get_int_array_region = unsafe { functions.v1_6.GetIntArrayRegion };
    unsafe {
        get_int_array_region(env, array, 0, len as jni::sys::jsize, elements.as_mut_ptr());
    }
    if let Some(err) = check_jni_exception(env) {
        eprintln!("JNI GetIntArrayRegion failed: {err}");
        return None;
    }
    Some(elements)
}

#[cfg(not(target_os = "android"))]
fn read_int_array(_env: *mut jni::sys::JNIEnv, _array: jni::sys::jintArray) -> Option<Vec<i32>> {
    None
}

/// Bake an SDF atlas for the given glyph IDs at `ppem` pixels per em.
///
/// Returns the atlas RGBA8 data, dimensions, and per-glyph entries.
fn bake_atlas(
    font_data: &[u8],
    glyph_ids: &[u32],
    ppem: f32,
    supersample: i32,
) -> Result<(Vec<u8>, u32, u32, Vec<AtlasGlyph>), String> {
    let result = bake_sdf_atlas(font_data, glyph_ids, ppem, supersample, 0)
        .map_err(|e| format!("atlas bake failed: {e}"))?;
    Ok((
        result.atlas_rgba8,
        result.atlas_width as u32,
        result.atlas_height as u32,
        result.glyphs,
    ))
}

/// Platform-specific dimension stub for non-Android targets.
#[cfg(not(target_os = "android"))]
unsafe fn window_from_surface(
    _env: *mut jni::sys::JNIEnv,
    _surface: jni::sys::jobject,
) -> *mut std::ffi::c_void {
    std::ptr::null_mut()
}

/// Platform-specific dimension stub for non-Android targets.
#[cfg(not(target_os = "android"))]
unsafe fn window_dimensions(_window: *mut std::ffi::c_void) -> (u32, u32) {
    (0, 0)
}

/// Initialize the native renderer with an Android native window.
///
/// Creates a wgpu [`Instance`] and [`Surface`] from the ANativeWindow,
/// then initializes the adapter, device, and queue against the surface.
///
/// The ANativeWindow reference returned by `window_from_surface` is
/// retained for the lifetime of the wgpu Surface and released only in
/// [`shutdown`].
///
/// # Safety
///
/// `window` must be a valid non-null pointer to an `ANativeWindow` that
/// remains valid for the lifetime of the renderer.
pub unsafe fn init_renderer(
    width: u32,
    height: u32,
    window: *mut NativeWindowPtr,
) -> Result<(), AndroidError> {
    if window.is_null() {
        return Err(AndroidError::InvalidSurfaceHandle);
    }

    // Create wgpu instance.
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN | wgpu::Backends::GL,
        flags: wgpu::InstanceFlags::empty(),
        backend_options: Default::default(),
        display: None,
        memory_budget_thresholds: Default::default(),
    });

    // Create surface from the native window.
    let (surface, _retained_window) =
        unsafe { create_surface_from_window(&instance, window, width, height)? };

    let mut renderer = Renderer::new(RendererConfig {
        width,
        height,
        ..RendererConfig::default()
    });
    futures::executor::block_on(renderer.init_device(instance, surface))
        .map_err(AndroidError::Render)?;

    let mut state = lock_state()?;
    let existing_doc = if state.is_some() {
        // Re-initialization: release previous surface/window but preserve document.
        let existing = state.as_mut().unwrap();
        let existing_doc = existing.document.take();
        shutdown_locked(existing);
        existing_doc
    } else {
        None
    };

    // Initialize a default document if none exists.
    let doc = existing_doc.unwrap_or(Document::default());

    // Pick up any AssetManager previously configured via paperSetAssetManager,
    // so Kotlin can call it before the renderer exists.
    let configured_asset_manager = {
        let am_guard = ASSET_MANAGER.lock().ok();
        am_guard.and_then(|g| g.as_ref().map(|p| AssetManagerPtr(p.0)))
    };

    *state = Some(NativeRenderState {
        renderer: Some(renderer),
        document: Some(doc),
        window: Some(NativeWindow(window)),
        instances: Vec::new(),
        asset_manager: configured_asset_manager,
        atlas_texture: None,
        atlas_view: None,
        atlas_sampler: None,
        atlas_width: 0,
        atlas_height: 0,
        atlas_entries: Vec::new(),
        atlas_data: None,
    });

    Ok(())
}

/// Initialize the document with optional initial text.
pub fn init_document(text: Option<String>) -> Result<(), AndroidError> {
    let doc = match text {
        Some(t) => Document::new(t)?,
        None => Document::default(),
    };
    let mut state = lock_state()?;
    if state.is_some() {
        state.as_mut().unwrap().document = Some(doc);
    } else {
        // Pick up any AssetManager previously configured via paperSetAssetManager.
        let configured_asset_manager = {
            let am_guard = ASSET_MANAGER.lock().ok();
            am_guard.and_then(|g| g.as_ref().map(|p| AssetManagerPtr(p.0)))
        };
        *state = Some(NativeRenderState {
            renderer: None,
            document: Some(doc),
            window: None,
            instances: Vec::new(),
            asset_manager: configured_asset_manager,
            atlas_texture: None,
            atlas_view: None,
            atlas_sampler: None,
            atlas_width: 0,
            atlas_height: 0,
            atlas_entries: Vec::new(),
            atlas_data: None,
        });
    }
    Ok(())
}

/// Resize the renderer surface.
pub fn resize(width: u32, height: u32) -> Result<(), AndroidError> {
    if width == 0 || height == 0 {
        return Ok(());
    }
    let mut state = lock_state()?;
    if let Some(renderer) = state.as_mut().and_then(|s| s.renderer.as_mut()) {
        renderer.resize(width, height);
    }
    Ok(())
}

/// Render one frame. Returns true if a frame was rendered, false if
/// the frame was skipped (idle, no dirty flag, or renderer not yet
/// bound to a surface).
pub fn render_frame() -> Result<bool, AndroidError> {
    let mut state = lock_state()?;
    let Some(state_mut) = state.as_mut() else {
        return Ok(false);
    };
    let Some(renderer) = state_mut.renderer.as_mut() else {
        return Ok(false);
    };
    // Upload any pending instances before rendering.
    if !state_mut.instances.is_empty() {
        renderer.upload_text_instances(&state_mut.instances);
        state_mut.instances.clear();
    }
    match renderer.render_frame() {
        Ok(()) => Ok(true),
        // The renderer exists but has not been bound to a wgpu surface/device.
        Err(RenderError::DeviceCreation(msg)) if msg == "renderer not initialized" => Ok(false),
        Err(e) => Err(AndroidError::Render(e)),
    }
}

/// Shut down the renderer and release all GPU resources.
///
/// The retained ANativeWindow reference is released only after the
/// renderer (and thus the wgpu Surface) is dropped.
pub fn shutdown() {
    if let Ok(mut state) = lock_state() {
        if let Some(s) = state.as_mut() {
            shutdown_locked(s);
        }
        *state = None;
    }
}

fn shutdown_locked(state: &mut NativeRenderState) {
    state.renderer = None;
    // Document is preserved across surface recreation; only cleared on full shutdown.
    state.instances.clear();
    // Atlas resources are owned by the renderer; drop them here.
    state.atlas_texture = None;
    state.atlas_view = None;
    state.atlas_sampler = None;
    state.atlas_width = 0;
    state.atlas_height = 0;
    state.atlas_entries.clear();
    state.atlas_data = None;
    if let Some(NativeWindow(window)) = state.window.take() {
        unsafe {
            release_native_window(window);
        }
    }
}

/// Get document text length (in UTF-8 bytes) for JNI round-trip.
pub fn document_text_len() -> usize {
    match lock_state() {
        Ok(s) => {
            let guard = s;
            guard
                .as_ref()
                .and_then(|s| s.document.as_ref())
                .map(|d| d.snapshot().text.len())
                .unwrap_or(0)
        }
        Err(_) => 0,
    }
}

/// Get document revision for JNI round-trip.
pub fn document_revision() -> u64 {
    match lock_state() {
        Ok(s) => {
            let guard = s;
            guard
                .as_ref()
                .and_then(|s| s.document.as_ref())
                .map(|d| d.revision())
                .unwrap_or(0)
        }
        Err(_) => 0,
    }
}

/// Get renderer info string for JNI round-trip.
pub fn renderer_info() -> String {
    match lock_state() {
        Ok(s) => {
            let guard = s;
            match guard.as_ref().and_then(|s| s.renderer.as_ref()) {
                Some(r) => format!(
                    "noat-render v0.1.0, initialized=true, surface={}x{}",
                    r.config().width,
                    r.config().height
                ),
                None => "noat-render v0.1.0, not initialized".to_string(),
            }
        }
        Err(_) => "noat-render v0.1.0, not initialized".to_string(),
    }
}

/// Get document text as UTF-8 String.
pub fn document_text() -> Option<String> {
    match lock_state() {
        Ok(s) => {
            let guard = s;
            guard
                .as_ref()
                .and_then(|s| s.document.as_ref())
                .map(|d| d.snapshot().text.clone())
        }
        Err(_) => None,
    }
}

/// Get cursor cluster index.
pub fn cursor_cluster() -> usize {
    match lock_state() {
        Ok(s) => {
            let guard = s;
            guard
                .as_ref()
                .and_then(|s| s.document.as_ref())
                .map(|d| d.cursor())
                .unwrap_or(0)
        }
        Err(_) => 0,
    }
}

/// Set editor snapshot from Android (primary text editing API).
///
/// Converts UTF-16 Java String offsets to UTF-8 via [`noat_unicode`],
/// updates the [`Document`], and returns true on success.
///
/// Returns false if:
/// - No document is initialized
/// - UTF-16 offsets fall inside multi-byte sequences or surrogate pairs
/// - Revision is not strictly greater than the document's current revision
pub fn set_editor_snapshot(
    text: &str,
    selection_start_utf16: i32,
    selection_end_utf16: i32,
    composing_start_utf16: i32,
    composing_end_utf16: i32,
    revision: i64,
) -> bool {
    let mut state = match lock_state() {
        Ok(s) => s,
        Err(_) => return false,
    };

    let Some(doc) = state.as_mut().and_then(|s| s.document.as_mut()) else {
        return false;
    };

    // Revision must be strictly greater than current revision.
    let current_rev = doc.revision();
    if revision <= current_rev as i64 {
        return false;
    }

    // Convert UTF-16 offsets to UTF-8 byte offsets.
    let selection_start = utf16_to_utf8_safe(text, selection_start_utf16 as u32);
    let selection_end = utf16_to_utf8_safe(text, selection_end_utf16 as u32);
    let (composing_start, composing_end) = if composing_start_utf16 < 0 || composing_end_utf16 < 0 {
        (None, None)
    } else {
        (
            Some(utf16_to_utf8_safe(text, composing_start_utf16 as u32)),
            Some(utf16_to_utf8_safe(text, composing_end_utf16 as u32)),
        )
    };

    // Convert UTF-8 byte offsets to cluster indices.
    let start_cluster = match utf8_to_cluster_safe(text, selection_start) {
        Some(c) => c,
        None => return false,
    };
    let end_cluster = match utf8_to_cluster_safe(text, selection_end) {
        Some(c) => c,
        None => return false,
    };

    // Build the new snapshot.
    let new_text = text.to_string();
    let mut snapshot = match noat_core::DocumentSnapshot::new(new_text) {
        Ok(s) => s,
        Err(_) => return false,
    };
    snapshot.revision = revision as u64;

    // Set selection.
    match noat_core::Selection::new(start_cluster, end_cluster) {
        Ok(sel) => snapshot.selection = sel,
        Err(_) => return false,
    }

    // Set composing region if provided.
    if let (Some(cs), Some(ce)) = (composing_start, composing_end) {
        let cs_cluster = match utf8_to_cluster_safe(text, cs) {
            Some(c) => c,
            None => return false,
        };
        let ce_cluster = match utf8_to_cluster_safe(text, ce) {
            Some(c) => c,
            None => return false,
        };
        if cs_cluster <= ce_cluster {
            snapshot.composition = Some(noat_core::Composition {
                text: text[cs..ce].to_string(),
                cursor: 0,
            });
        }
    }

    // Apply atomically.
    doc.apply_snapshot(snapshot).is_ok()
}

/// Safely convert UTF-16 offset to UTF-8 byte offset.
/// Returns the offset clamped to valid boundaries if invalid.
fn utf16_to_utf8_safe(text: &str, utf16_offset: u32) -> usize {
    match noat_unicode::utf16_to_utf8(text, noat_unicode::Utf16Units(utf16_offset as usize)) {
        Ok(noat_unicode::Utf8Bytes(b)) => b,
        Err(_) => {
            // Fallback: clamp to nearest valid boundary.
            if utf16_offset as usize <= text.len() {
                utf16_offset as usize
            } else {
                text.len()
            }
        }
    }
}

/// Safely convert UTF-8 byte offset to cluster index.
/// Returns None if the offset is invalid or inside a multi-byte sequence.
fn utf8_to_cluster_safe(text: &str, byte_offset: usize) -> Option<usize> {
    match noat_unicode::utf8_to_grapheme(text, noat_unicode::Utf8Bytes(byte_offset)) {
        Ok(noat_unicode::GraphemeIndex(i)) => Some(i),
        Err(_) => None,
    }
}

/// Upload glyph instances to the renderer.
pub fn upload_instances(instances: &[RenderSdfGlyphInstance]) {
    let mut state = match lock_state() {
        Ok(s) => s,
        Err(_) => return,
    };
    let state_mut = match state.as_mut() {
        Some(s) => s,
        None => return,
    };
    if let Some(renderer) = state_mut.renderer.as_mut() {
        renderer.upload_text_instances(instances);
    } else {
        // Store for later upload when renderer is available.
        state_mut.instances.extend_from_slice(instances);
    }
}

/// Clear all glyph instances.
pub fn clear_instances() {
    let mut state = match lock_state() {
        Ok(s) => s,
        Err(_) => return,
    };
    let state_mut = match state.as_mut() {
        Some(s) => s,
        None => return,
    };
    if let Some(renderer) = state_mut.renderer.as_mut() {
        renderer.clear_instances();
    }
    state_mut.instances.clear();
}

// ===========================================================================
// JNI exported functions
//
// All functions use the standard JNI naming convention:
// Java_com_example_noat_PaperLib_<method>
// and are exported with #[unsafe(no_mangle)].
// ===========================================================================

/// JNI: paperInitWithSurface - initialize native renderer with Android surface.
///
/// Kotlin: `external fun paperInitWithSurface(surface: Surface): Boolean`
///
/// Returns JNI_TRUE on success, JNI_FALSE on failure.
#[unsafe(no_mangle)]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperInitWithSurface(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    surface: jni::sys::jobject,
) -> jni::sys::jboolean {
    let window = unsafe { window_from_surface(env, surface) };
    if window.is_null() {
        return jni::sys::JNI_FALSE;
    }

    let (width, height) = unsafe { window_dimensions(window) };

    match unsafe { init_renderer(width, height, window) } {
        Ok(()) => {
            // NOTE: window reference is retained in NativeRenderState and released
            // in paperShutdown. Do NOT release here.
            jni::sys::JNI_TRUE
        }
        Err(_) => jni::sys::JNI_FALSE,
    }
}

/// JNI: paperResize - resize the renderer surface.
///
/// Kotlin: `external fun paperResize(width: Int, height: Int): Unit`
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperResize(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    width: jni::sys::jint,
    height: jni::sys::jint,
) {
    let _ = resize(width as u32, height as u32);
}

/// JNI: paperRenderFrame - render one frame.
///
/// Kotlin: `external fun paperRenderFrame(): Unit`
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperRenderFrame(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    let _ = render_frame();
}

/// JNI: paperShutdown - shut down the native renderer.
///
/// Kotlin: `external fun paperShutdown(): Unit`
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperShutdown(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    shutdown();
}

/// JNI: paperCaretUpdate - advance the caret blink clock.
///
/// Kotlin: `external fun paperCaretUpdate(dtSeconds: Float): Boolean`
///
/// Caret visibility is tracked client-side in Android; this returns false
/// to indicate the native layer does not manage caret blinking.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperCaretUpdate(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    _dt_seconds: jni::sys::jfloat,
) -> jni::sys::jboolean {
    jni::sys::JNI_FALSE
}

/// JNI: paperGetInfo - get renderer info string.
///
/// Kotlin: `external fun paperGetInfo(): String`
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperGetInfo(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) -> jni::sys::jstring {
    let info = renderer_info();
    unsafe { jni_string_from_rust(env, info) }
}

/// Check for a pending JNI exception and clear it, returning an error description.
#[cfg(target_os = "android")]
fn check_jni_exception(env: *mut jni::sys::JNIEnv) -> Option<String> {
    let functions = unsafe { &*(*env) };
    let exception_check = unsafe { functions.v1_4.ExceptionCheck };
    let has_exception = unsafe { exception_check(env) } != jni::sys::JNI_FALSE;
    if has_exception {
        let exception_describe = unsafe { functions.v1_4.ExceptionDescribe };
        unsafe { exception_describe(env) };
        let exception_clear = unsafe { functions.v1_4.ExceptionClear };
        unsafe { exception_clear(env) };
        Some("JNI exception occurred".to_string())
    } else {
        None
    }
}

#[cfg(not(target_os = "android"))]
fn check_jni_exception(_env: *mut jni::sys::JNIEnv) -> Option<String> {
    None
}

/// Helper: create a Java jstring from a Rust String using raw JNI calls.
///
/// Converts the Rust String (UTF-8) to UTF-16 code units and calls
/// `NewString(unicode: *const jchar, len: jsize)`. Does NOT assume the
/// Rust string is NUL-terminated or Modified UTF-8.
#[cfg(target_os = "android")]
unsafe fn jni_string_from_rust(env: *mut jni::sys::JNIEnv, s: String) -> jni::sys::jstring {
    let functions = unsafe { &*(*env) };
    let new_string = unsafe { functions.v1_6.NewString };

    // Encode Rust String (UTF-8) to UTF-16 code units.
    let utf16: Vec<u16> = s.encode_utf16().collect();
    if utf16.is_empty() {
        return unsafe { new_string(env, std::ptr::null(), 0) };
    }

    let result = unsafe { new_string(env, utf16.as_ptr(), utf16.len() as jni::sys::jsize) };
    if let Some(err) = check_jni_exception(env) {
        eprintln!("JNI NewString failed: {err}");
    }
    result
}

#[cfg(not(target_os = "android"))]
unsafe fn jni_string_from_rust(_env: *mut jni::sys::JNIEnv, _s: String) -> jni::sys::jstring {
    std::ptr::null_mut()
}

/// Helper: convert a Java jstring to a Rust String using raw JNI calls.
///
/// Reads the string length with `GetStringLength()` (jchar count), then
/// copies the UTF-16 code units with `GetStringRegion()` into a buffer,
/// and converts with `String::from_utf16()`. Does NOT treat Java UTF-16
/// as Modified UTF-8 or as NUL-terminated.
#[cfg(target_os = "android")]
unsafe fn jni_string_to_rust(
    env: *mut jni::sys::JNIEnv,
    jstr: jni::sys::jstring,
) -> Option<String> {
    if jstr.is_null() {
        return None;
    }
    let functions = unsafe { &*(*env) };
    let get_length = unsafe { functions.v1_6.GetStringLength };
    let len = unsafe { get_length(env, jstr) } as usize;
    if let Some(err) = check_jni_exception(env) {
        eprintln!("JNI GetStringLength failed: {err}");
        return None;
    }
    let mut buf: Vec<u16> = vec![0u16; len];
    let get_region = unsafe { functions.v1_6.GetStringRegion };
    unsafe {
        get_region(env, jstr, 0, len as jni::sys::jsize, buf.as_mut_ptr());
    }
    if let Some(err) = check_jni_exception(env) {
        eprintln!("JNI GetStringRegion failed: {err}");
        return None;
    }
    String::from_utf16(&buf).ok()
}

#[cfg(not(target_os = "android"))]
unsafe fn jni_string_to_rust(
    _env: *mut jni::sys::JNIEnv,
    _jstr: jni::sys::jstring,
) -> Option<String> {
    None
}

/// JNI: paperSetAssetManager - set the Android asset manager.
///
/// Kotlin: `external fun paperSetAssetManager(assetManager: AssetManager): Unit`
///
/// Converts the Java AssetManager jobject to a native AAssetManager pointer
/// via the Android NDK `AAssetManager_fromJava()` function. A direct cast of
/// the jobject is incorrect.
///
/// The AssetManager is stored in a persistent static so it is not silently
/// discarded when Kotlin calls this before the renderer/native state exists.
/// Native initialization (`init_renderer`/`init_document`) picks up the
/// previously configured AssetManager.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperSetAssetManager(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    asset_manager: jni::sys::jobject,
) {
    if asset_manager.is_null() {
        // Clear any previously set manager.
        if let Ok(mut guard) = ASSET_MANAGER.lock() {
            *guard = None;
        }
        if let Ok(mut state) = lock_state() {
            if let Some(s) = state.as_mut() {
                s.asset_manager = None;
            }
        }
        return;
    }

    // Convert the Java AssetManager jobject to a native AAssetManager pointer
    // via the Android NDK AAssetManager_fromJava() function.
    let am = unsafe { ndk::AAssetManager_fromJava(env, asset_manager) };
    if am.is_null() {
        return;
    }

    // Store in the persistent static so it survives renderer init/recreation.
    if let Ok(mut guard) = ASSET_MANAGER.lock() {
        *guard = Some(AssetManagerPtr(am as *mut std::ffi::c_void));
    }

    // Also populate render state if it already exists.
    if let Ok(mut state) = lock_state() {
        if let Some(s) = state.as_mut() {
            s.asset_manager = Some(AssetManagerPtr(am as *mut std::ffi::c_void));
        }
    }
}

/// Host-side stub for `paperSetAssetManager`. The Android NDK is unavailable
/// off-device, so this is a no-op that keeps the JNI symbol present for
/// host compilation without retaining any native pointer.
#[cfg(not(target_os = "android"))]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperSetAssetManager(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    _asset_manager: jni::sys::jobject,
) {
    // No-op on host: cannot convert a Java AssetManager without the NDK.
    // The real implementation lives in the #[cfg(target_os = "android")]
    // variant above.
}

/// JNI: paperSetQuality - set rendering quality.
///
/// Kotlin: `external fun paperSetQuality(quality: Int): Unit`
///
/// Not yet implemented.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperSetQuality(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    _quality: jni::sys::jint,
) {
    // Not yet implemented.
}

/// JNI: paperSetLight - set lighting parameters.
///
/// Kotlin: `external fun paperSetLight(...): Unit`
///
/// Not yet implemented.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperSetLight(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    _dir_x: jni::sys::jfloat,
    _dir_y: jni::sys::jfloat,
    _dir_z: jni::sys::jfloat,
    _color_r: jni::sys::jfloat,
    _color_g: jni::sys::jfloat,
    _color_b: jni::sys::jfloat,
    _intensity: jni::sys::jfloat,
    _ambient: jni::sys::jfloat,
    _env_r: jni::sys::jfloat,
    _env_g: jni::sys::jfloat,
    _env_b: jni::sys::jfloat,
    _env_intensity: jni::sys::jfloat,
) {
    // Not yet implemented.
}

/// JNI: paperSetMaterial - set material parameters.
///
/// Kotlin: `external fun paperSetMaterial(...): Unit`
///
/// Not yet implemented.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperSetMaterial(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    _paper_type: jni::sys::jint,
    _r: jni::sys::jfloat,
    _g: jni::sys::jfloat,
    _b: jni::sys::jfloat,
    _roughness: jni::sys::jfloat,
    _specular_strength: jni::sys::jfloat,
    _specular_roughness: jni::sys::jfloat,
    _fiber_strength: jni::sys::jfloat,
    _grain_scale: jni::sys::jfloat,
    _thickness: jni::sys::jfloat,
) {
    // Not yet implemented.
}

/// JNI: paperSetSize - set paper size.
///
/// Kotlin: `external fun paperSetSize(sizeId: String): Unit`
///
/// Not yet implemented.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperSetSize(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    _size_id: jni::sys::jstring,
) {
    // Not yet implemented.
}

/// JNI: paperTextUploadInstances - upload glyph instances to GPU.
///
/// Kotlin: `external fun paperTextUploadInstances(instances: FloatArray, count: Int): Unit`
///
/// Instances are stored and uploaded on the next render_frame() call.
///
/// The float array must contain exactly `count * 16` elements, matching
/// the `SdfGlyphInstance` layout:
///   [pos_x, pos_y, scale_x, scale_y, color_r, color_g, color_b, color_a,
///    rotation, cluster_id, uv_x, uv_y, uv_w, uv_h, pad0, pad1] per instance.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextUploadInstances(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    instances: jni::sys::jfloatArray,
    count: jni::sys::jint,
) {
    const STRIDE: usize = 16; // floats per SdfGlyphInstance

    if instances.is_null() {
        return;
    }

    let count = count.max(0) as usize;

    let functions = unsafe { &*(*env) };

    // Validate array length against count * stride with overflow check.
    let get_array_length = unsafe { functions.v1_4.GetArrayLength };
    let array_len = unsafe { get_array_length(env, instances as jni::sys::jarray) } as usize;
    if let Some(err) = check_jni_exception(env) {
        eprintln!("JNI GetArrayLength failed: {err}");
        return;
    }
    let needed = match count.checked_mul(STRIDE) {
        Some(n) => n,
        None => {
            eprintln!("instance count overflow: {} * {}", count, STRIDE);
            return;
        }
    };
    if array_len < needed {
        eprintln!(
            "float array too short: need {} floats for {} instances, got {}",
            needed, count, array_len
        );
        return;
    }

    // Copy float data into a Rust-owned vector using GetFloatArrayRegion
    // (safe, length-aware copy; no raw slice from unverified length).
    let mut elements: Vec<f32> = vec![0.0f32; needed];
    let get_float_array_region = unsafe { functions.v1_6.GetFloatArrayRegion };
    unsafe {
        get_float_array_region(
            env,
            instances,
            0,
            needed as jni::sys::jsize,
            elements.as_mut_ptr(),
        );
    }
    if let Some(err) = check_jni_exception(env) {
        eprintln!("JNI GetFloatArrayRegion failed: {err}");
        return;
    }

    let instances: Vec<RenderSdfGlyphInstance> = elements
        .chunks(STRIDE)
        .take(count)
        .map(|c| RenderSdfGlyphInstance {
            pos_x: c[0],
            pos_y: c[1],
            scale_x: c[2],
            scale_y: c[3],
            color_r: c[4],
            color_g: c[5],
            color_b: c[6],
            color_a: c[7],
            rotation: c[8],
            cluster_id: c[9],
            uv_x: c[10],
            uv_y: c[11],
            uv_w: c[12],
            uv_h: c[13],
            pad0: c[14],
            pad1: c[15],
        })
        .collect();
    upload_instances(&instances);
}

/// JNI: paperTextClearInstances - clear glyph instances.
///
/// Kotlin: `external fun paperTextClearInstances(): Unit`
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextClearInstances(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    clear_instances();
}

/// JNI: paperTextSetEditorSnapshot - set editor state from snapshot.
///
/// Kotlin: `external fun paperTextSetEditorSnapshot(text, selectionStartUtf16, selectionEndUtf16, composingStartUtf16, composingEndUtf16, revision): Boolean`
///
/// Converts UTF-16 Java String to UTF-8, validates offsets, and updates
/// the native document. Returns true on success, false on failure.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextSetEditorSnapshot(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    text: jni::sys::jstring,
    selection_start_utf16: jni::sys::jint,
    selection_end_utf16: jni::sys::jint,
    composing_start_utf16: jni::sys::jint,
    composing_end_utf16: jni::sys::jint,
    revision: jni::sys::jlong,
) -> jni::sys::jboolean {
    let text_str = match unsafe { jni_string_to_rust(env, text) } {
        Some(s) => s,
        None => return jni::sys::JNI_FALSE,
    };

    let success = set_editor_snapshot(
        &text_str,
        selection_start_utf16,
        selection_end_utf16,
        composing_start_utf16,
        composing_end_utf16,
        revision,
    );

    if success {
        jni::sys::JNI_TRUE
    } else {
        jni::sys::JNI_FALSE
    }
}

// ---- Deprecated legacy incremental API (all not yet implemented) ----

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextInsert(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    _text: jni::sys::jstring,
) {
    // Deprecated: use paperTextSetEditorSnapshot instead.
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextBackspace(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    // Deprecated: use paperTextSetEditorSnapshot instead.
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextEnter(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    // Deprecated: use paperTextSetEditorSnapshot instead.
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextMoveLeft(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    // Deprecated: use paperTextSetEditorSnapshot instead.
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextMoveRight(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    // Deprecated: use paperTextSetEditorSnapshot instead.
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextMoveUp(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    // Deprecated: use paperTextSetEditorSnapshot instead.
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextMoveDown(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    // Deprecated: use paperTextSetEditorSnapshot instead.
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextMoveToLineStart(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    // Deprecated: use paperTextSetEditorSnapshot instead.
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextMoveToLineEnd(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    // Deprecated: use paperTextSetEditorSnapshot instead.
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextSetCursor(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    _cluster_index: jni::sys::jint,
) {
    // Deprecated: use paperTextSetEditorSnapshot instead.
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextSetComposing(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    _text: jni::sys::jstring,
) {
    // Deprecated: use paperTextSetEditorSnapshot instead.
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextClearComposing(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    // Deprecated: use paperTextSetEditorSnapshot instead.
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextDeleteForward(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    // Deprecated: use paperTextSetEditorSnapshot instead.
}

/// JNI: paperTextGetDocument - get document text.
///
/// Kotlin: `external fun paperTextGetDocument(): String`
///
/// Returns the current document text as a Java String, or null if no
/// document is initialized.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextGetDocument(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) -> jni::sys::jstring {
    let text = match document_text() {
        Some(t) => t,
        None => return std::ptr::null_mut(),
    };
    unsafe { jni_string_from_rust(env, text) }
}

/// JNI: paperTextGetCursorCluster - get cursor cluster index.
///
/// Kotlin: `external fun paperTextGetCursorCluster(): Int`
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextGetCursorCluster(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) -> jni::sys::jint {
    cursor_cluster() as jni::sys::jint
}

/// JNI: paperTextGetCursorX - get cursor X position.
///
/// Kotlin: `external fun paperTextGetCursorX(): Float`
///
/// Not yet implemented: cursor X requires layout integration.
/// Returns 0.0.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextGetCursorX(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) -> jni::sys::jfloat {
    0.0
}

/// JNI: paperTextGetCursorY - get cursor Y position.
///
/// Kotlin: `external fun paperTextGetCursorY(): Float`
///
/// Not yet implemented: cursor Y requires layout integration.
/// Returns 0.0.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextGetCursorY(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) -> jni::sys::jfloat {
    0.0
}

/// JNI: paperTextGetCursorLine - get cursor line index.
///
/// Kotlin: `external fun paperTextGetCursorLine(): Int`
///
/// Not yet implemented: cursor line requires layout integration.
/// Returns 0.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextGetCursorLine(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) -> jni::sys::jint {
    0
}

/// Helper: create a JSON error response string.
fn json_error(message: &str) -> String {
    format!("{{\"error\": \"{}\"}}", message)
}

/// Helper: create a JSON error response from a String.
fn json_error_string(message: String) -> String {
    format!("{{\"error\": \"{}\"}}", message)
}

/// JNI: paperShapeText - shape text (diagnostic/export).
///
/// Kotlin: `external fun paperShapeText(fontName, text, fontSize, direction, script, language): String`
///
/// Returns JSON with shaped glyph positions, or a JSON error object if
/// shaping cannot be performed. Font is loaded from Android assets via
/// the stored AAssetManager pointer.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperShapeText(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    font_name: jni::sys::jstring,
    text: jni::sys::jstring,
    font_size: jni::sys::jfloat,
    direction: jni::sys::jstring,
    script: jni::sys::jstring,
    language: jni::sys::jstring,
) -> jni::sys::jstring {
    let font_name_str = match unsafe { jni_string_to_rust(env, font_name) } {
        Some(s) => s,
        None => {
            let err = json_error("missing font_name");
            return unsafe { jni_string_from_rust(env, err) };
        }
    };
    let text_str = match unsafe { jni_string_to_rust(env, text) } {
        Some(s) => s,
        None => {
            let err = json_error("missing text");
            return unsafe { jni_string_from_rust(env, err) };
        }
    };
    let direction_str = match unsafe { jni_string_to_rust(env, direction) } {
        Some(s) => s,
        None => "ltr".to_string(),
    };
    let script_str = match unsafe { jni_string_to_rust(env, script) } {
        Some(s) => s,
        None => "Latn".to_string(),
    };
    let language_str = match unsafe { jni_string_to_rust(env, language) } {
        Some(s) => s,
        None => "en".to_string(),
    };

    let dir = direction_from_kotlin(&direction_str);
    let scr = script_from_kotlin(&script_str);

    // Get the AAssetManager pointer from global render state.
    let asset_manager = {
        let state = match lock_state() {
            Ok(s) => s,
            Err(_) => {
                let err = json_error("render state unavailable");
                return unsafe { jni_string_from_rust(env, err) };
            }
        };
        match state.as_ref().and_then(|s| s.asset_manager.as_ref()) {
            Some(AssetManagerPtr(am)) => *am,
            None => {
                let err = json_error("asset manager not set; call paperSetAssetManager first");
                return unsafe { jni_string_from_rust(env, err) };
            }
        }
    };

    // Load font bytes from assets.
    let font_data = unsafe { load_font_asset(asset_manager, &font_name_str) };
    let font_data = match font_data {
        Some(d) => d,
        None => {
            let err = json_error_string(format!("font asset not found: {font_name_str}"));
            return unsafe { jni_string_from_rust(env, err) };
        }
    };

    // Shape the text.
    let result = shape_text(&text_str, &font_data, font_size, dir, scr, &language_str);

    match result {
        Ok(run) => {
            // Build JSON response with glyph positions.
            let mut json = String::from("{\"glyph_count\":");
            json.push_str(&run.glyph_count.to_string());
            json.push_str(",\"used_fallback\":");
            json.push_str(&run.used_fallback.to_string());
            json.push_str(",\"glyphs\":[");
            for (i, g) in run.instances.iter().enumerate() {
                if i > 0 {
                    json.push(',');
                }
                json.push_str("{\"glyph_id\":");
                json.push_str(&g.glyph_id.to_string());
                json.push_str(",\"cluster_id\":");
                json.push_str(&g.cluster_id.to_string());
                json.push_str(",\"x_advance\":");
                json.push_str(&g.x_advance.to_string());
                json.push_str(",\"y_advance\":");
                json.push_str(&g.y_advance.to_string());
                json.push_str(",\"x_offset\":");
                json.push_str(&g.x_offset.to_string());
                json.push_str(",\"y_offset\":");
                json.push_str(&g.y_offset.to_string());
                json.push_str(",\"x_pos\":");
                json.push_str(&g.x_pos.to_string());
                json.push_str(",\"y_pos\":");
                json.push_str(&g.y_pos.to_string());
                json.push('}');
            }
            json.push(']');
            json.push('}');
            unsafe { jni_string_from_rust(env, json) }
        }
        Err(e) => {
            let err = json_error(&format!("shaping failed: {e}"));
            unsafe { jni_string_from_rust(env, err) }
        }
    }
}

// JNI: paperTextPrepareAtlas - prepare glyph atlas for text rendering.
/// Kotlin: `external fun paperTextPrepareAtlas(glyphIds: IntArray, ppem: Float, supersample: Int, fontName: String): String`
///
/// Returns JSON with atlas dimensions and glyph entries, or a JSON error
/// object if the atlas cannot be baked. Font is loaded from Android assets
/// via the stored AAssetManager pointer.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextPrepareAtlas(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    glyph_ids: jni::sys::jintArray,
    ppem: jni::sys::jfloat,
    supersample: jni::sys::jint,
    font_name: jni::sys::jstring,
) -> jni::sys::jstring {
    let font_name_str = match unsafe { jni_string_to_rust(env, font_name) } {
        Some(s) => s,
        None => {
            let err = json_error("missing font_name");
            return unsafe { jni_string_from_rust(env, err) };
        }
    };

    // Read glyph IDs from the Java int array.
    let id_array = match read_int_array(env, glyph_ids) {
        Some(a) => a,
        None => {
            let err = json_error("missing or empty glyph_ids");
            return unsafe { jni_string_from_rust(env, err) };
        }
    };

    // Get the AAssetManager pointer from global render state.
    let asset_manager = {
        let state = match lock_state() {
            Ok(s) => s,
            Err(_) => {
                let err = json_error("render state unavailable");
                return unsafe { jni_string_from_rust(env, err) };
            }
        };
        match state.as_ref().and_then(|s| s.asset_manager.as_ref()) {
            Some(AssetManagerPtr(am)) => *am,
            None => {
                let err = json_error("asset manager not set; call paperSetAssetManager first");
                return unsafe { jni_string_from_rust(env, err) };
            }
        }
    };

    // Load font bytes from assets.
    let font_data = unsafe { load_font_asset(asset_manager, &font_name_str) };
    let font_data = match font_data {
        Some(d) => d,
        None => {
            let err = json_error_string(format!("font asset not found: {font_name_str}"));
            return unsafe { jni_string_from_rust(env, err) };
        }
    };

    // Bake the SDF atlas.
    let glyph_ids_u32: Vec<u32> = id_array.iter().map(|&x| x as u32).collect();
    let (atlas_data, atlas_w, atlas_h, entries) =
        match bake_atlas(&font_data, &glyph_ids_u32, ppem, supersample) {
            Ok(r) => r,
            Err(e) => {
                let err = json_error(&format!("atlas bake failed: {e}"));
                return unsafe { jni_string_from_rust(env, err) };
            }
        };

    // Store the atlas data and entries in global state for later upload.
    {
        let mut state = match lock_state() {
            Ok(s) => s,
            Err(_) => {
                let err = json_error("render state unavailable");
                return unsafe { jni_string_from_rust(env, err) };
            }
        };
        let state_mut = match state.as_mut() {
            Some(s) => s,
            None => {
                let err = json_error("render state unavailable");
                return unsafe { jni_string_from_rust(env, err) };
            }
        };
        state_mut.atlas_entries = entries.clone();
        state_mut.atlas_width = atlas_w;
        state_mut.atlas_height = atlas_h;
        state_mut.atlas_data = Some(atlas_data);
    }

    // Build JSON response with atlas metadata.
    let mut json = String::from("{\"atlas_width\":");
    json.push_str(&atlas_w.to_string());
    json.push_str(",\"atlas_height\":");
    json.push_str(&atlas_h.to_string());
    json.push_str(",\"glyph_count\":");
    json.push_str(&id_array.len().to_string());
    json.push_str(",\"entries\":[");
    for (i, g) in entries.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        json.push_str("{\"glyph_id\":");
        json.push_str(&g.glyph_id.to_string());
        json.push_str(",\"atlas_x\":");
        json.push_str(&g.atlas_x.to_string());
        json.push_str(",\"atlas_y\":");
        json.push_str(&g.atlas_y.to_string());
        json.push_str(",\"atlas_w\":");
        json.push_str(&g.atlas_w.to_string());
        json.push_str(",\"atlas_h\":");
        json.push_str(&g.atlas_h.to_string());
        json.push_str(",\"advance_x\":");
        json.push_str(&g.advance_x.to_string());
        json.push_str(",\"bearing_x\":");
        json.push_str(&g.bearing_x.to_string());
        json.push_str(",\"x_min\":");
        json.push_str(&g.x_min.to_string());
        json.push_str(",\"y_min\":");
        json.push_str(&g.y_min.to_string());
        json.push_str(",\"x_max\":");
        json.push_str(&g.x_max.to_string());
        json.push_str(",\"y_max\":");
        json.push_str(&g.y_max.to_string());
        json.push('}');
    }
    json.push(']');
    json.push('}');
    unsafe { jni_string_from_rust(env, json) }
}

/// JNI: paperTextSetAtlas - set the glyph atlas.
///
/// Kotlin: `external fun paperTextSetAtlas(): Unit`
///
/// Uploads the baked SDF atlas (from paperTextPrepareAtlas) to a GPU
/// texture and stores the texture/view/sampler for glyph rendering.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_example_noat_PaperLib_paperTextSetAtlas(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) -> jni::sys::jboolean {
    let mut state = match lock_state() {
        Ok(s) => s,
        Err(_) => return jni::sys::JNI_FALSE,
    };
    let state_mut = match state.as_mut() {
        Some(s) => s,
        None => return jni::sys::JNI_FALSE,
    };

    let Some(atlas_data) = state_mut.atlas_data.take() else {
        // No baked atlas data available; caller must call
        // paperTextPrepareAtlas first.
        return jni::sys::JNI_FALSE;
    };

    let Some(renderer) = state_mut.renderer.as_mut() else {
        return jni::sys::JNI_FALSE;
    };

    match renderer.set_atlas_texture(&atlas_data, state_mut.atlas_width, state_mut.atlas_height) {
        Ok(()) => jni::sys::JNI_TRUE,
        Err(_) => jni::sys::JNI_FALSE,
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_render_state_new() {
        let state = NativeRenderState::new();
        assert!(state.renderer().is_none());
        assert!(state.document().is_none());
        assert!(state.window.is_none());
        assert!(state.instances.is_empty());
    }

    #[test]
    fn init_document_sets_state() {
        // init_document uses global state; just verify it doesn't panic.
        let result = init_document(Some("hello".to_string()));
        assert!(result.is_ok());
        assert_eq!(document_text_len(), 5);
        assert_eq!(document_revision(), 0);
        // Clean up for other tests.
        shutdown();
    }

    #[test]
    fn document_text_len_empty() {
        shutdown();
        assert_eq!(document_text_len(), 0);
        assert_eq!(document_revision(), 0);
    }

    #[test]
    fn render_frame_without_renderer_returns_false() {
        shutdown();
        let result = render_frame().unwrap();
        assert!(!result);
    }

    #[test]
    fn resize_zero_dimensions_no_op() {
        shutdown();
        let result = resize(0, 0);
        assert!(result.is_ok());
    }

    #[test]
    fn resize_no_panic() {
        shutdown();
        let result = resize(1080, 1920);
        assert!(result.is_ok());
    }

    #[test]
    fn shutdown_releases_state() {
        init_document(Some("test".to_string())).unwrap();
        assert_eq!(document_text_len(), 4);
        shutdown();
        assert_eq!(document_text_len(), 0);
    }

    #[test]
    fn renderer_info_not_initialized() {
        shutdown();
        let info = renderer_info();
        assert!(info.contains("not initialized"));
    }

    #[test]
    fn document_text_returns_text() {
        init_document(Some("hello world".to_string())).unwrap();
        let text = document_text().unwrap();
        assert_eq!(text, "hello world");
        shutdown();
    }

    #[test]
    fn cursor_cluster_default_zero() {
        shutdown();
        assert_eq!(cursor_cluster(), 0);
    }

    #[test]
    fn set_editor_snapshot_rejects_stale_revision() {
        init_document(Some("hello".to_string())).unwrap();
        // Revision 0 is not > current revision 0.
        assert!(!set_editor_snapshot("hello", 0, 0, -1, -1, 0));
        // Revision 1 should succeed.
        assert!(set_editor_snapshot("hello", 0, 0, -1, -1, 1));
        shutdown();
    }

    #[test]
    fn upload_and_clear_instances() {
        let inst = RenderSdfGlyphInstance {
            pos_x: 10.0,
            pos_y: 20.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            color_r: 0.0,
            color_g: 0.0,
            color_b: 0.0,
            color_a: 1.0,
            cluster_id: 5.0,
            uv_x: 0.0,
            uv_y: 0.0,
            uv_w: 1.0,
            uv_h: 1.0,
            pad0: 0.0,
            pad1: 0.0,
        };
        upload_instances(&[inst]);
        clear_instances();
        // Just verify no panic.
    }
}
