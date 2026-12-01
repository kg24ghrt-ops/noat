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

use noat_core::{Document, DocumentError};
use noat_render::{RenderError, Renderer, RendererConfig};
use thiserror::Error;

/// Errors from Android/JNI operations.
#[derive(Debug, Error)]
pub enum AndroidError {
    #[error("JNI error: {0}")]
    Jni(String),
    #[error("renderer not initialized")]
    RendererNotInitialized,
    #[error("invalid surface handle")]
    InvalidSurfaceHandle,
    #[error("document error: {0}")]
    Document(#[from] DocumentError),
    #[error("render error: {0}")]
    Render(#[from] noat_render::RenderError),
}

/// Opaque handle to a native renderer instance.
///
/// Stored by the Kotlin layer as a long pointer and passed back to JNI
/// functions on each call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeRendererHandle(pub usize);

/// Native render state owned by the Android embedder.
pub struct NativeRenderState {
    pub renderer: Option<Renderer>,
    pub document: Option<Document>,
    pub handle: NativeRendererHandle,
}

impl NativeRenderState {
    pub fn new(handle: NativeRendererHandle) -> Self {
        Self {
            renderer: None,
            document: None,
            handle,
        }
    }

    pub fn renderer(&self) -> Option<&Renderer> {
        self.renderer.as_ref()
    }

    pub fn document(&self) -> Option<&Document> {
        self.document.as_ref()
    }
}

/// Initialize the native renderer with an Android native window.
///
/// Creates a wgpu [`Instance`] and [`Surface`] from the ANativeWindow,
/// then initializes the adapter, device, and queue against the surface.
///
/// # Safety
///
/// `window` must be a valid non-null pointer to an `ANativeWindow` that
/// remains valid for the lifetime of the renderer.
pub unsafe fn init_renderer(
    state: &mut NativeRenderState,
    window: *mut ndk_sys::ANativeWindow,
    width: u32,
    height: u32,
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

    // Build Android raw window handle from the ANativeWindow pointer.
    let raw_window_handle = raw_window_handle::AndroidNdkWindowHandle::new(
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

    let mut renderer = Renderer::new(RendererConfig {
        width,
        height,
        ..RendererConfig::default()
    });
    futures::executor::block_on(renderer.init_device(instance, surface))
        .map_err(AndroidError::Render)?;

    state.renderer = Some(renderer);

    Ok(())
}

/// Initialize the document with optional initial text.
pub fn init_document(
    state: &mut NativeRenderState,
    text: Option<String>,
) -> Result<(), AndroidError> {
    let doc = match text {
        Some(t) => Document::new(t)?,
        None => Document::default(),
    };
    state.document = Some(doc);
    Ok(())
}

/// Resize the renderer surface.
pub fn resize(state: &mut NativeRenderState, width: u32, height: u32) -> Result<(), AndroidError> {
    if width == 0 || height == 0 {
        return Ok(());
    }
    if let Some(renderer) = state.renderer.as_mut() {
        renderer.resize(width, height);
    }
    Ok(())
}

/// Render one frame. Returns true if a frame was rendered, false if
/// the frame was skipped (idle, no dirty flag, or renderer not yet
/// bound to a surface).
pub fn render_frame(state: &mut NativeRenderState) -> Result<bool, AndroidError> {
    let Some(renderer) = state.renderer.as_mut() else {
        return Ok(false);
    };
    match renderer.render_frame() {
        Ok(()) => Ok(true),
        // The renderer exists but has not been bound to a wgpu surface/device.
        // No frame is rendered; report false rather than treating it as a failure.
        Err(RenderError::DeviceCreation(msg)) if msg == "renderer not initialized" => Ok(false),
        Err(e) => Err(AndroidError::Render(e)),
    }
}

/// Shut down the renderer and release all GPU resources.
pub fn shutdown(state: &mut NativeRenderState) {
    state.renderer = None;
}

/// Get document text length (in UTF-8 bytes) for JNI round-trip.
pub fn document_text_len(state: &NativeRenderState) -> usize {
    state
        .document
        .as_ref()
        .map(|d| d.snapshot().text.len())
        .unwrap_or(0)
}

/// Get document revision for JNI round-trip.
pub fn document_revision(state: &NativeRenderState) -> u64 {
    state.document.as_ref().map(|d| d.revision()).unwrap_or(0)
}

// ---------------------------------------------------------------------------
// JNI exported functions
// ---------------------------------------------------------------------------

/// JNI: paperInitWithSurface - initialize native renderer with Android surface.
///
/// Kotlin signature: `external fun paperInitWithSurface(surface: Surface): Unit`
///
/// # Safety
///
/// Caller must ensure `env` is valid for the current thread and `handle`
/// points to valid native render state.
#[allow(deprecated)]
pub unsafe extern "C" fn paper_init_with_surface(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    surface: jni::sys::jobject,
    handle: jni::sys::jlong,
) -> jni::sys::jboolean {
    if handle == 0 {
        return jni::sys::JNI_FALSE;
    }

    // Convert the Java Surface to an ANativeWindow.
    let window = unsafe { ndk_sys::ANativeWindow_fromSurface(env as *mut _, surface) };
    if window.is_null() {
        return jni::sys::JNI_FALSE;
    }

    let state = unsafe { &mut *(handle as *mut NativeRenderState) };

    // Get surface dimensions from the native window.
    let width = unsafe { ndk_sys::ANativeWindow_getWidth(window) } as u32;
    let height = unsafe { ndk_sys::ANativeWindow_getHeight(window) } as u32;

    let result = unsafe { init_renderer(state, window, width, height) };

    // ANativeWindow_fromSurface returns a reference we must release.
    unsafe {
        ndk_sys::ANativeWindow_release(window);
    }

    match result {
        Ok(()) => jni::sys::JNI_TRUE,
        Err(_) => jni::sys::JNI_FALSE,
    }
}

/// JNI: paperResize - resize the renderer surface.
///
/// Kotlin signature: `external fun paperResize(width: Int, height: Int): Unit`
///
/// # Safety
///
/// Caller must ensure `env` is valid for the current thread and `handle`
/// points to valid native render state.
#[allow(deprecated)]
pub unsafe extern "C" fn paper_resize(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    width: jni::sys::jint,
    height: jni::sys::jint,
    handle: jni::sys::jlong,
) {
    let _ = env;
    if handle == 0 {
        return;
    }
    let state = unsafe { &mut *(handle as *mut NativeRenderState) };
    let _ = resize(state, width as u32, height as u32);
}

/// JNI: paperRenderFrame - render one frame.
///
/// Kotlin signature: `external fun paperRenderFrame(): Unit`
///
/// # Safety
///
/// Caller must ensure `env` is valid for the current thread and `handle`
/// points to valid native render state.
#[allow(deprecated)]
pub unsafe extern "C" fn paper_render_frame(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    handle: jni::sys::jlong,
) {
    let _ = env;
    if handle == 0 {
        return;
    }
    let state = unsafe { &mut *(handle as *mut NativeRenderState) };
    let _ = render_frame(state);
}

/// JNI: paperShutdown - shut down the native renderer.
///
/// Kotlin signature: `external fun paperShutdown(): Unit`
///
/// # Safety
///
/// Caller must ensure `env` is valid for the current thread and `handle`
/// points to valid native render state.
#[allow(deprecated)]
pub unsafe extern "C" fn paper_shutdown(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    handle: jni::sys::jlong,
) {
    let _ = env;
    if handle == 0 {
        return;
    }
    let state = unsafe { &mut *(handle as *mut NativeRenderState) };
    shutdown(state);
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_render_state_new() {
        let state = NativeRenderState::new(NativeRendererHandle(0));
        assert!(state.renderer().is_none());
        assert!(state.document().is_none());
        assert_eq!(state.handle.0, 0);
    }

    #[test]
    fn init_document_sets_state() {
        let mut state = NativeRenderState::new(NativeRendererHandle(0));
        let result = init_document(&mut state, Some("hello".to_string()));
        assert!(result.is_ok());
        assert_eq!(document_text_len(&state), 5);
        assert_eq!(document_revision(&state), 0);
    }

    #[test]
    fn document_text_len_empty() {
        let state = NativeRenderState::new(NativeRendererHandle(0));
        assert_eq!(document_text_len(&state), 0);
    }

    #[test]
    fn render_frame_without_renderer_returns_false() {
        let mut state = NativeRenderState::new(NativeRendererHandle(0));
        let result = render_frame(&mut state).unwrap();
        assert!(!result);
    }

    #[test]
    fn resize_zero_dimensions_no_op() {
        let mut state = NativeRenderState::new(NativeRendererHandle(0));
        let result = resize(&mut state, 0, 0);
        assert!(result.is_ok());
    }

    #[test]
    fn resize_no_panic() {
        let mut state = NativeRenderState::new(NativeRendererHandle(0));
        let result = resize(&mut state, 1080, 1920);
        assert!(result.is_ok());
    }

    #[test]
    fn init_renderer_with_null_window_returns_error() {
        let mut state = NativeRenderState::new(NativeRendererHandle(0));
        let result = unsafe { init_renderer(&mut state, std::ptr::null_mut(), 720, 1280) };
        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            AndroidError::InvalidSurfaceHandle
        ));
    }
}
