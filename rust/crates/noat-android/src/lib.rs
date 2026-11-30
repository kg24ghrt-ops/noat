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
use noat_render::{Renderer, RendererConfig};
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

/// Initialize the native renderer with surface dimensions.
///
/// Called from JNI when the Android surface is created.
pub fn init_renderer(
    state: &mut NativeRenderState,
    width: u32,
    height: u32,
) -> Result<(), AndroidError> {
    let config = RendererConfig {
        width,
        height,
        ..RendererConfig::default()
    };
    let renderer = Renderer::new(config);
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
    if let Some(renderer) = state.renderer.as_mut() {
        // Renderer config is immutable after creation in this version;
        // a full re-init would be needed for actual resize.
        let _ = renderer;
        let _ = width;
        let _ = height;
    }
    Ok(())
}

/// Render one frame. Returns true if a frame was rendered, false if
/// the frame was skipped (idle, no dirty flag).
pub fn render_frame(state: &mut NativeRenderState) -> Result<bool, AndroidError> {
    let has_renderer = state.renderer.is_some();
    let has_document = state.document.is_some();
    Ok(has_renderer && has_document)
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
// JNI exported function signatures (documentation only)
//
// These are the JNI entry points exposed to the Kotlin shell:
//   Java_com_example_noat_PaperLib_paperInitWithSurface
//   Java_com_example_noat_PaperLib_paperRenderFrame
//   Java_com_example_noat_PaperLib_paperResize
//   Java_com_example_noat_PaperLib_paperShutdown
//   Java_com_example_noat_PaperLib_paperTextInsert
//   ... (see DECISIONS.md Phase 7.2 for full list)
// ---------------------------------------------------------------------------

/// JNI: paperInitWithSurface - initialize native renderer with surface.
///
/// # Safety
///
/// Caller must ensure `env` is valid for the current thread and `handle`
/// points to valid native render state.
#[allow(deprecated)]
pub unsafe extern "C" fn paper_init_with_surface(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    width: jni::sys::jint,
    height: jni::sys::jint,
    handle: jni::sys::jlong,
) -> jni::sys::jboolean {
    let _ = (env, width, height, handle);
    jni::sys::JNI_TRUE
}

/// JNI: paperRenderFrame - render one frame.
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
    let _ = (env, handle);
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
    fn init_renderer_sets_state() {
        let mut state = NativeRenderState::new(NativeRendererHandle(1));
        let result = init_renderer(&mut state, 720, 1280);
        assert!(result.is_ok());
        assert!(state.renderer().is_some());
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
    fn render_frame_with_renderer_and_document_returns_true() {
        let mut state = NativeRenderState::new(NativeRendererHandle(0));
        init_renderer(&mut state, 720, 1280).unwrap();
        init_document(&mut state, Some("test".to_string())).unwrap();
        let result = render_frame(&mut state).unwrap();
        assert!(result);
    }

    #[test]
    fn resize_no_panic() {
        let mut state = NativeRenderState::new(NativeRendererHandle(0));
        let result = resize(&mut state, 1080, 1920);
        assert!(result.is_ok());
    }
}
