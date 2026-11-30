package com.example.noat.input

import android.text.Editable
import android.text.Selection
import android.text.Spannable
import android.text.style.SuggestionSpan
import android.util.Log
import com.example.noat.PaperLib
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlin.math.max

/**
 * Publishes EditorSnapshot to native layer.
 *
 * Observes Editable changes, coalesces rapid updates during batch editing,
 * and publishes the latest snapshot via JNI.
 */
class EditorSnapshotPublisher(
    private val paperLib: PaperLib,
    private val scope: CoroutineScope = CoroutineScope(Dispatchers.Main),
    /** Invoked on the publishing thread when a snapshot is accepted by the native layer. */
    private val onSnapshotAccepted: ((EditorSnapshot) -> Unit)? = null
) {

    /** Current editor state. */
    private var currentText = ""
    private var currentSelectionStart = 0
    private var currentSelectionEnd = 0
    private var currentComposingStart = -1
    private var currentComposingEnd = -1
    private var revision = 0L

    /** Reentrancy guard to prevent feedback loops. */
    private var isPublishing = false

    /** Tracks whether we're inside a batch edit. */
    private var batchDepth = 0

    /** Pending snapshot to publish after batch ends. */
    private var pendingSnapshot: EditorSnapshot? = null

    /** Flow for debugging/observation. */
    private val snapshotFlow = MutableSharedFlow<EditorSnapshot>(replay = 1)
    val snapshots: SharedFlow<EditorSnapshot> = snapshotFlow

    /** Captures snapshot from Editable and publishes if changed. */
    fun onTextChanged(editable: Editable) {
        if (isPublishing) return
        updateFromEditable(editable)
        publishIfChanged()
    }

    /** Captures snapshot from Editable and publishes if changed. */
    fun onSelectionChanged(editable: Editable, selStart: Int, selEnd: Int) {
        if (isPublishing) return
        updateSelectionFromEditable(editable, selStart, selEnd)
        publishIfChanged()
    }

    /** Called when batch edit begins. */
    fun onBeginBatchEdit() {
        batchDepth++
    }

    /** Called when batch edit ends. */
    fun onEndBatchEdit(editable: Editable) {
        batchDepth = max(0, batchDepth - 1)
        if (batchDepth == 0) {
            // Batch ended, publish any pending snapshot
            if (pendingSnapshot != null) {
                doPublish(pendingSnapshot!!)
                pendingSnapshot = null
            } else {
                updateFromEditable(editable)
                publishIfChanged()
            }
        }
    }

    /** Updates internal state from Editable. */
    private fun updateFromEditable(editable: Editable) {
        currentText = editable.toString()
        updateSelectionFromEditable(editable, Selection.getSelectionStart(editable), Selection.getSelectionEnd(editable))
        updateComposingFromEditable(editable)
    }

    /** Updates selection offsets. */
    private fun updateSelectionFromEditable(editable: Editable, selStart: Int, selEnd: Int) {
        currentSelectionStart = selStart.coerceIn(0, editable.length)
        currentSelectionEnd = selEnd.coerceIn(0, editable.length)
    }

    /** Updates composing region from spans indicating composing text. */
    private fun updateComposingFromEditable(editable: Editable) {
        // Check for spans that indicate composing text
        // SuggestionSpan is commonly used for composing text
        val spans = editable.getSpans(0, editable.length, SuggestionSpan::class.java)
        if (spans.isNotEmpty()) {
            // Use the first composing span
            val span = spans[0]
            currentComposingStart = editable.getSpanStart(span)
            currentComposingEnd = editable.getSpanEnd(span)
        } else {
            currentComposingStart = -1
            currentComposingEnd = -1
        }
    }

    /** Creates snapshot from current state. */
    private fun createSnapshot(): EditorSnapshot {
        revision++
        return EditorSnapshot(
            text = currentText,
            selectionStartUtf16 = currentSelectionStart,
            selectionEndUtf16 = currentSelectionEnd,
            composingStartUtf16 = currentComposingStart,
            composingEndUtf16 = currentComposingEnd,
            revision = revision
        )
    }

    /** Publishes snapshot if content changed. */
    private fun publishIfChanged() {
        val snapshot = createSnapshot()
        if (batchDepth > 0) {
            pendingSnapshot = snapshot
            return
        }
        doPublish(snapshot)
    }

    /** Actually publishes snapshot to native via JNI. */
    private fun doPublish(snapshot: EditorSnapshot) {
        if (!snapshot.isValid()) {
            Log.w("NOAT/Input", "Invalid snapshot, skipping: $snapshot")
            return
        }
        isPublishing = true
        scope.launch {
            try {
                val success = paperLib.paperTextSetEditorSnapshot(
                    text = snapshot.text,
                    selectionStartUtf16 = snapshot.selectionStartUtf16,
                    selectionEndUtf16 = snapshot.selectionEndUtf16,
                    composingStartUtf16 = snapshot.composingStartUtf16,
                    composingEndUtf16 = snapshot.composingEndUtf16,
                    revision = snapshot.revision
                )
                if (success) {
                    onSnapshotAccepted?.invoke(snapshot)
                    snapshotFlow.tryEmit(snapshot)
                    Log.d("NOAT/Input", "Published snapshot rev=${snapshot.revision} len=${snapshot.text.length} sel=${snapshot.selectionStartUtf16}-${snapshot.selectionEndUtf16} comp=${snapshot.composingStartUtf16}-${snapshot.composingEndUtf16}")
                } else {
                    Log.w("NOAT/Input", "Native rejected snapshot rev=${snapshot.revision}")
                }
            } catch (e: Exception) {
                Log.e("NOAT/Input", "JNI error publishing snapshot", e)
            } finally {
                isPublishing = false
            }
        }
    }
}