package com.example.noat.input

import android.text.Editable
import android.util.Log
import android.view.KeyEvent
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.view.inputmethod.TextAttribute
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.ExtractedText
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch

/**
 * InputConnectionWrapper that delegates to framework InputConnection and observes changes.
 *
 * This preserves all framework IME behavior (candidate window, auto-capitalization, etc.)
 * while publishing editor snapshots to the native layer after delegation.
 */
class PaperInputConnectionWrapper(
    private val target: InputConnection,
    private val editorInfo: EditorInfo,
    private val publisher: EditorSnapshotPublisher,
    private val scope: CoroutineScope = CoroutineScope(Dispatchers.IO)
) : InputConnectionWrapper(target, true) {

    /** The actual Editable buffer we observe. */
    private var editable: Editable? = null

    init {
        // Ensure EditorInfo is properly configured for multiline text
        editorInfo.inputType = EditorInfo.TYPE_CLASS_TEXT or
            EditorInfo.TYPE_TEXT_FLAG_MULTI_LINE or
            EditorInfo.TYPE_TEXT_FLAG_IME_MULTI_LINE
        editorInfo.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            EditorInfo.IME_FLAG_NO_FULLSCREEN
    }

    /** Sets the Editable buffer to observe. Called by PaperEditText. */
    fun setEditable(editable: Editable) {
        this.editable = editable
    }

    override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
        val result = super.commitText(text, newCursorPosition)
        if (result && editable != null) {
            publisher.onTextChanged(editable!!)
        }
        return result
    }

    override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean {
        val result = super.setComposingText(text, newCursorPosition)
        if (result && editable != null) {
            publisher.onTextChanged(editable!!)
        }
        return result
    }

    override fun setComposingText(text: CharSequence?, newCursorPosition: Int, textAttribute: TextAttribute?): Boolean {
        val result = super.setComposingText(text, newCursorPosition, textAttribute)
        if (result && editable != null) {
            publisher.onTextChanged(editable!!)
        }
        return result
    }

    override fun setComposingRegion(start: Int, end: Int): Boolean {
        val result = super.setComposingRegion(start, end)
        if (result && editable != null) {
            publisher.onTextChanged(editable!!)
        }
        return result
    }

    override fun finishComposingText(): Boolean {
        val result = super.finishComposingText()
        if (result && editable != null) {
            publisher.onTextChanged(editable!!)
        }
        return result
    }

    override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
        val result = super.deleteSurroundingText(beforeLength, afterLength)
        if (result && editable != null) {
            publisher.onTextChanged(editable!!)
        }
        return result
    }

    override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int): Boolean {
        val result = super.deleteSurroundingTextInCodePoints(beforeLength, afterLength)
        if (result && editable != null) {
            publisher.onTextChanged(editable!!)
        }
        return result
    }

    override fun setSelection(start: Int, end: Int): Boolean {
        val result = super.setSelection(start, end)
        if (result && editable != null) {
            publisher.onSelectionChanged(editable!!, start, end)
        }
        return result
    }

    override fun beginBatchEdit(): Boolean {
        publisher.onBeginBatchEdit()
        return super.beginBatchEdit()
    }

    override fun endBatchEdit(): Boolean {
        val result = super.endBatchEdit()
        if (result && editable != null) {
            publisher.onEndBatchEdit(editable!!)
        }
        return result
    }

    override fun sendKeyEvent(event: KeyEvent): Boolean {
        // Let framework handle key events normally
        return super.sendKeyEvent(event)
    }

    override fun performEditorAction(actionId: Int): Boolean {
        // Let framework handle editor actions
        return super.performEditorAction(actionId)
    }

    override fun getTextBeforeCursor(n: Int, flags: Int): CharSequence? {
        return super.getTextBeforeCursor(n, flags)
    }

    override fun getTextAfterCursor(n: Int, flags: Int): CharSequence? {
        return super.getTextAfterCursor(n, flags)
    }

    override fun getSelectedText(flags: Int): CharSequence? {
        return super.getSelectedText(flags)
    }

    override fun getExtractedText(request: ExtractedTextRequest, flags: Int): ExtractedText? {
        return super.getExtractedText(request, flags)
    }
}