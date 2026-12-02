package com.example.noat.input

import android.content.Context
import android.text.Editable
import android.text.TextWatcher
import android.util.AttributeSet
import android.util.Log
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.widget.EditText
import androidx.core.view.WindowInsetsCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch

/**
 * PaperEditText - A minimal EditText subclass that provides a framework-managed InputConnection
 * wrapped with PaperInputConnectionWrapper for native snapshot publishing.
 *
 * Key design:
 * - Calls super.onCreateInputConnection() to get framework IME behavior
 * - Wraps the framework connection with PaperInputConnectionWrapper
 * - Observes Editable changes directly for snapshot publishing
 * - Does NOT implement its own IME protocol
 */
class PaperEditText @JvmOverloads constructor(
    context: Context,
    attrs: AttributeSet? = null,
    defStyleAttr: Int = android.R.attr.editTextStyle
) : EditText(context, attrs, defStyleAttr) {

    private var snapshotPublisher: EditorSnapshotPublisher? = null
    private var wrapper: PaperInputConnectionWrapper? = null
    private var scope = CoroutineScope(Dispatchers.IO)

    /** Weak reference to the wrapper for external access if needed. */
    private var wrapperRef: java.lang.ref.WeakReference<PaperInputConnectionWrapper>? = null

    /** Guards against duplicate TextWatcher registration across InputConnection recreations. */
    private var textWatcherRegistered = false

    init {
        // Configure as multiline text editor
        inputType = android.text.InputType.TYPE_CLASS_TEXT or
            android.text.InputType.TYPE_TEXT_FLAG_MULTI_LINE or
            android.text.InputType.TYPE_TEXT_FLAG_IME_MULTI_LINE
        imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
        
        // Ensure view is focusable
        isFocusable = true
        isFocusableInTouchMode = true
        
        // Visually unobtrusive but valid for IME
        setBackgroundColor(android.graphics.Color.TRANSPARENT)
        setTextColor(android.graphics.Color.TRANSPARENT)
        isCursorVisible = false
        visibility = VISIBLE
    }

    /** Sets the snapshot publisher. Called from MainActivity after creation. */
    fun setSnapshotPublisher(publisher: EditorSnapshotPublisher, scope: CoroutineScope = CoroutineScope(Dispatchers.IO)) {
        this.snapshotPublisher = publisher
        this.scope = scope
    }

    /** Returns the current wrapper, or creates one if needed. */
    fun getWrapper(): PaperInputConnectionWrapper? = wrapperRef?.get()

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
        // Get framework InputConnection (handles IME protocol, candidates, etc.)
        val frameworkConnection = super.onCreateInputConnection(outAttrs) ?: return super.onCreateInputConnection(outAttrs)
        
        // Ensure EditorInfo is properly populated for multiline
        outAttrs.inputType = inputType
        outAttrs.imeOptions = imeOptions
        
        // Create wrapper that delegates to framework and observes changes
        val publisher = snapshotPublisher ?: return frameworkConnection
        wrapper = PaperInputConnectionWrapper(frameworkConnection, outAttrs, publisher, scope)
        wrapperRef = java.lang.ref.WeakReference(wrapper!!)
        
        // Give wrapper access to our Editable
        wrapper!!.setEditable(text)
        
        // Observe text changes directly as backup. Register once to avoid
        // duplicate snapshot publishing when onCreateInputConnection is
        // called multiple times during the view lifecycle.
        if (!textWatcherRegistered) {
            addTextChangedListener(textWatcher)
            textWatcherRegistered = true
        }
        
        return wrapper!!
    }

    /** Direct TextWatcher as backup for snapshot publishing. */
    private val textWatcher = object : TextWatcher {
        override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
        override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {
            snapshotPublisher?.onTextChanged(text)
        }
        override fun afterTextChanged(s: Editable?) {}
    }

    override fun onSelectionChanged(selStart: Int, selEnd: Int) {
        super.onSelectionChanged(selStart, selEnd)
        snapshotPublisher?.onSelectionChanged(text, selStart, selEnd)
    }

    /** Clears the wrapper reference on detach. */
    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        wrapperRef?.clear()
        wrapperRef = null
    }
}