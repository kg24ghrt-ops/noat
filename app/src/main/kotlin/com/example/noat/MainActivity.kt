package com.example.noat

import android.content.Context
import android.os.Bundle
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.util.Log
import android.view.KeyEvent
import android.view.View
import android.view.ViewTreeObserver
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.view.Choreographer
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.widget.Button
import android.widget.EditText
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.updatePadding
import com.example.noat.R
import com.google.android.material.floatingactionbutton.FloatingActionButton
import kotlin.math.max
import kotlin.math.min
import kotlin.text.Regex

// Custom EditText that provides our custom InputConnection.
class PaperEditText @JvmOverloads constructor(
    context: Context,
    attrs: android.util.AttributeSet? = null,
    defStyleAttr: Int = android.R.attr.editTextStyle
) : EditText(context, attrs, defStyleAttr) {

    private var customInputConnection: InputConnection? = null

    fun setCustomInputConnection(connection: InputConnection?) {
        customInputConnection = connection
    }

    override fun onCreateInputConnection(editorInfo: EditorInfo): InputConnection {
        return customInputConnection ?: super.onCreateInputConnection(editorInfo)
    }
}

class MainActivity : AppCompatActivity(), SurfaceHolder.Callback {

    private lateinit var vulkanSurface: SurfaceView
    private lateinit var imeInput: PaperEditText
    private val paperLib = PaperLib()
    private var currentPaperIndex = 0
    private var currentSizeIndex = 0
    private var isRendering = false
    private var lastFrameTimeNanos: Long = 0

    // IME lifecycle state
    private var hasWindowFocus = false
    private var isImeVisible = false
    private var imeRequested = false
    private var viewAttached = false

    // Document state (mirrors the C++ TextDocument).
    private var documentText = ""
    private var documentCursor = 0
    private var documentSelectionStart = 0
    private var documentSelectionEnd = 0

    // Shaped run results.
    private var shapedGlyphCount = 0
    private var shapedClusterCount = 0
    private var shapedGlyphIds = IntArray(0)
    private var shapedXPos = FloatArray(0)
    private var shapedYPos = FloatArray(0)
    private var shapedXAdvance = FloatArray(0)
    private var shapedClusterIds = IntArray(0)

    // Atlas meta.
    private var atlasWidth = 0
    private var atlasHeight = 0
    private var atlasGlyphs = emptyList<AtlasGlyphEntry>()

    // Built GPU instances.
    private var gpuInstances = FloatArray(0)
    private var gpuInstanceCount = 0

    private var needsReshape = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        WindowCompat.setDecorFitsSystemWindows(window, false)

        setContentView(R.layout.activity_main)

        ViewCompat.setOnApplyWindowInsetsListener(findViewById(android.R.id.content)) { view, windowInsets ->
            val insets = windowInsets.getInsets(WindowInsetsCompat.Type.systemBars())
            view.updatePadding(
                left = insets.left,
                top = insets.top,
                right = insets.right,
                bottom = insets.bottom
            )
            val imeInsets = windowInsets.getInsets(WindowInsetsCompat.Type.ime())
            val surfaceHeight = resources.displayMetrics.heightPixels - insets.top - insets.bottom - imeInsets.bottom
            paperLib.paperResize(resources.displayMetrics.widthPixels, max(surfaceHeight, 1))
            needsReshape = true
            windowInsets
        }

        vulkanSurface = findViewById(R.id.vulkan_surface)
        vulkanSurface.setZOrderOnTop(false)
        vulkanSurface.holder.setFormat(android.graphics.PixelFormat.RGBA_8888)
        vulkanSurface.holder.addCallback(this)

        // SurfaceView should not steal focus from IME target
        vulkanSurface.isFocusable = false
        vulkanSurface.isFocusableInTouchMode = false
        vulkanSurface.setOnClickListener {
            requestImeFocus()
        }

        imeInput = findViewById(R.id.ime_input)
        imeInput.isFocusable = true
        imeInput.isFocusableInTouchMode = true
        imeInput.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_IME_MULTI_LINE
        imeInput.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
        
        // Set custom InputConnection that forwards to native
        val customInputConnection = PaperInputConnection(imeInput, false)
        imeInput.setCustomInputConnection(customInputConnection)
        
        imeInput.setOnEditorActionListener { _, actionId, _ ->
            if (actionId == EditorInfo.IME_ACTION_DONE ||
                actionId == EditorInfo.IME_ACTION_NEXT ||
                actionId == EditorInfo.IME_ACTION_UNSPECIFIED
            ) {
                commitEnter()
                true
            } else false
        }

        // Observe IME visibility via window insets
        ViewCompat.setOnApplyWindowInsetsListener(imeInput) { _, windowInsets ->
            val imeInsets = windowInsets.getInsets(WindowInsetsCompat.Type.ime())
            val wasVisible = isImeVisible
            isImeVisible = imeInsets.bottom > 0
            if (wasVisible != isImeVisible) {
                logIme("IME visibility changed: visible=$isImeVisible")
            }
            windowInsets
        }

        // Observe view attachment
        imeInput.viewTreeObserver.addOnWindowAttachListener(object : ViewTreeObserver.OnWindowAttachListener {
            override fun onWindowAttached(v: View) {
                viewAttached = true
                logIme("IME input attached to window")
                maybeShowIme()
            }
            override fun onWindowDetached(v: View) {
                viewAttached = false
                logIme("IME input detached from window")
            }
        })

        // Track focus changes
        imeInput.setOnFocusChangeListener { _, hasFocus ->
            logIme("IME input focus changed: hasFocus=$hasFocus")
        }

        // TextWatcher that handles all editing operations via native
        imeInput.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}

            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {
                if (s == null) return
                val newText = s.toString()
                if (newText != documentText) {
                    // Delegate to native for proper UTF-8/grapheme handling
                    syncFromEditText(newText, start, before, count)
                }
            }

            override fun afterTextChanged(s: Editable?) {}
        })

        paperLib.paperSetAssetManager(assets)
        paperLib.paperSetSize(DefaultPaperSizeId)

        val types = PaperMaterialPresets.values()
        val fab = findViewById<FloatingActionButton>(R.id.fab)
        fab.setOnClickListener {
            currentPaperIndex = (currentPaperIndex + 1) % types.size
            val type = types[currentPaperIndex]
            paperLib.paperSetMaterial(
                type.ordinal,
                0.92f, 0.94f, 0.98f,
                0.4f, 0.1f, 0.6f, 0.5f, 1.0f, 0.08f
            )
        }

        val sizeButton = findViewById<Button>(R.id.size_button)
        sizeButton.text = PaperSizes[currentSizeIndex].name
        sizeButton.setOnClickListener {
            currentSizeIndex = (currentSizeIndex + 1) % PaperSizes.size
            val size = PaperSizes[currentSizeIndex]
            sizeButton.text = size.name
            paperLib.paperSetSize(size.id)
            needsReshape = true
        }
    }

    private fun requestImeFocus() {
        imeInput.requestFocus()
        maybeShowIme()
    }

    private fun maybeShowIme() {
        if (!hasWindowFocus || !viewAttached || imeRequested) return
        
        // Only show if not already visible
        if (isImeVisible) {
            logIme("IME already visible, skipping show")
            return
        }
        
        showIme()
    }

    private fun showIme() {
        val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
        val focused = imeInput.requestFocus()
        val shown = imm.showSoftInput(imeInput, InputMethodManager.SHOW_IMPLICIT)
        imeRequested = true
        logIme("showSoftInput: focused=$focused, shown=$shown")
    }

    private fun hideIme() {
        val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
        imm.hideSoftInputFromWindow(imeInput.windowToken, 0)
        imeRequested = false
        logIme("hideSoftInput")
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        hasWindowFocus = hasFocus
        logIme("Window focus changed: hasFocus=$hasFocus")
        if (hasFocus) {
            maybeShowIme()
        } else {
            imeRequested = false
        }
    }

    private fun syncFromEditText(newText: String, start: Int, before: Int, count: Int) {
        // Determine what changed and delegate to native
        if (count > before) {
            // Insertion
            val inserted = newText.substring(start, start + count)
            paperLib.paperTextInsert(inserted)
        } else if (before > count) {
            // Deletion (backspace or selection delete)
            val deletedCount = before - count
            repeat(deletedCount) {
                paperLib.paperTextBackspace()
            }
        }
        // Sync cursor from native after edit
        syncFromNative()
        needsReshape = true
    }

    private fun syncFromNative() {
        documentText = paperLib.paperTextGetDocument()
        documentCursor = paperLib.paperTextGetCursorCluster()
        // Update EditText to match native state without triggering TextWatcher
        if (imeInput.text.toString() != documentText) {
            imeInput.removeTextChangedListener(imeInput.tag as TextWatcher? ?: return)
            imeInput.setText(documentText)
            imeInput.setSelection(documentCursor.coerceIn(0, documentText.length))
            imeInput.addTextChangedListener(imeInput.tag as TextWatcher? ?: return)
        }
    }

    private fun commitEnter() {
        paperLib.paperTextEnter()
        syncFromNative()
        needsReshape = true
    }

    private fun commitBackspace() {
        if (documentCursor == 0) return
        paperLib.paperTextBackspace()
        syncFromNative()
        needsReshape = true
    }

    private fun performReshapeIfNeeded() {
        if (!needsReshape) return
        needsReshape = false

        val useMyanmar = documentText.any { it.code > 0x7F }
        val fontName = if (useMyanmar) "fonts/NotoSansMyanmar-VF.ttf" else "fonts/PatrickHand-Regular.ttf"
        val script = if (useMyanmar) "Mymr" else "latn"
        val language = if (useMyanmar) "my" else "en"

        val json = paperLib.paperShapeText(fontName, documentText, 24.0f, "ltr", script, language)
        parseShapedRun(json)

        buildGpuInstances(useMyanmar)

        val glyphIds = shapedGlyphIds.distinct().toIntArray()
        if (glyphIds.isNotEmpty()) {
            val atlasJson = paperLib.paperTextPrepareAtlas(glyphIds, 24.0f, 4, fontName)
            parseAtlasMeta(atlasJson)
            // Rebuild instances with atlas rects now that we have them.
            buildGpuInstances(useMyanmar)
        }

        paperLib.paperTextUploadInstances(gpuInstances, gpuInstanceCount)
        paperLib.paperTextSetAtlas()
    }

    private fun parseShapedRun(json: String) {
        val gcMatch = Regex("""\"glyph_count\":(\d+)""").find(json)
        shapedGlyphCount = if (gcMatch != null) gcMatch.groupValues[1].toInt() else 0
        val ccMatch = Regex("""\"cluster_count\":(\d+)""").find(json)
        shapedClusterCount = if (ccMatch != null) ccMatch.groupValues[1].toInt() else 0

        shapedGlyphIds = IntArray(shapedGlyphCount)
        shapedXPos = FloatArray(shapedGlyphCount)
        shapedYPos = FloatArray(shapedGlyphCount)
        shapedXAdvance = FloatArray(shapedGlyphCount)
        shapedClusterIds = IntArray(shapedGlyphCount)

        val instanceRegex = Regex("""\{"gid":(\d+),"x":([-\d.]+),"y":([-\d.]+),"xa":([-\d.]+),"ya":([-\d.]+),"xo":([-\d.]+),"yo":([-\d.]+),"cluster":(\d+)\}""")
        var idx = 0
        for (match in instanceRegex.findAll(json)) {
            if (idx >= shapedGlyphCount) break
            shapedGlyphIds[idx] = match.groupValues[1].toInt()
            shapedXPos[idx] = match.groupValues[2].toFloat()
            shapedYPos[idx] = match.groupValues[3].toFloat()
            shapedXAdvance[idx] = match.groupValues[4].toFloat()
            shapedClusterIds[idx] = match.groupValues[8].toInt()
            idx++
        }
    }

    private data class AtlasGlyphEntry(
        val gid: Int, val x: Int, val y: Int, val w: Int, val h: Int,
        val advanceX: Float, val bearingX: Float
    )

    private fun parseAtlasMeta(json: String) {
        val wMatch = Regex("""\"width\":(\d+)""").find(json)?.groupValues?.get(1)?.toIntOrNull() ?: 0
        val hMatch = Regex("""\"height\":(\d+)""").find(json)?.groupValues?.get(1)?.toIntOrNull() ?: 0
        atlasWidth = wMatch
        atlasHeight = hMatch
        atlasGlyphs = mutableListOf()
        val glyphRegex = Regex("""\{"gid":(\d+),"x":(\d+),"y":(\d+),"w":(\d+),"h":(\d+),"advance_x":([-\d.]+),"bearing_x":([-\d.]+)\}""")
        for (match in glyphRegex.findAll(json)) {
            atlasGlyphs = atlasGlyphs + AtlasGlyphEntry(
                match.groupValues[1].toInt(),
                match.groupValues[2].toInt(),
                match.groupValues[3].toInt(),
                match.groupValues[4].toInt(),
                match.groupValues[5].toInt(),
                match.groupValues[6].toFloat(),
                match.groupValues[7].toFloat()
            )
        }
    }

    private fun buildGpuInstances(useMyanmar: Boolean) {
        val mmToPxX = resources.displayMetrics.widthPixels.toFloat() / 210f
        val mmToPxY = resources.displayMetrics.heightPixels.toFloat() / 297f
        val ruleGapPx = 7.1f * mmToPxY
        val ruleTopPx = 25.4f * mmToPxY
        val marginXPx = 31.75f * mmToPxX
        val fontSizePx = 24.0f
        val lineWidthPx = (210f - 31.75f * 2f) * mmToPxX

        val instances = mutableListOf<Float>()
        var lineIdx = 0
        var baselineY = ruleTopPx
        var clusterIdx = 0
        val maxLines = 40

        while (clusterIdx < shapedGlyphCount && lineIdx < maxLines) {
            var lineX = marginXPx
            var clustersOnLine = 0

            while (clusterIdx < shapedGlyphCount) {
                val advance = shapedXAdvance[clusterIdx]
                val clusterAdvance = if (advance > 0) advance else fontSizePx * 0.6f

                if (clustersOnLine > 0 && lineX + clusterAdvance > lineWidthPx + marginXPx) {
                    break
                }

                val gid = shapedGlyphIds[clusterIdx]
                val ag = atlasGlyphs.find { it.gid == gid }
                val ax = if (ag != null) ag.x.toFloat() else 0f
                val ay = if (ag != null) ag.y.toFloat() else 0f
                val aw = if (ag != null) ag.w.toFloat() else fontSizePx * 0.5f
                val ah = if (ag != null) ag.h.toFloat() else fontSizePx * 0.8f

                val gx = lineX
                val gy = baselineY - ah

                instances += gx
                instances += gy
                instances += aw
                instances += ah
                instances += ax
                instances += ay
                instances += aw
                instances += ah
                instances += gid.toFloat()
                instances += shapedClusterIds[clusterIdx].toFloat()
                instances += 0f
                instances += 0f

                lineX += clusterAdvance
                clusterIdx++
                clustersOnLine++
            }

            baselineY += ruleGapPx
            lineIdx++
        }

        gpuInstances = instances.toFloatArray()
        gpuInstanceCount = shapedGlyphCount
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        val surface = holder.surface
        if (surface.isValid) {
            paperLib.paperInitWithSurface(surface)
            paperLib.paperSetSize(DefaultPaperSizeId)
        }
        startRenderLoop()
        // Don't request focus on surface - let IME input keep it
        maybeShowIme()
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        paperLib.paperResize(width, height)
        needsReshape = true
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        stopRenderLoop()
        paperLib.paperShutdown()
    }

    override fun onPause() {
        super.onPause()
        stopRenderLoop()
        hideIme()
    }

    override fun onResume() {
        super.onResume()
        startRenderLoop()
        // showIme will be called when window gets focus via onWindowFocusChanged
    }

    override fun onDestroy() {
        super.onDestroy()
        stopRenderLoop()
        paperLib.paperShutdown()
    }

    private fun startRenderLoop() {
        if (isRendering) return
        isRendering = true
        lastFrameTimeNanos = System.nanoTime()
        val callback = object : Choreographer.FrameCallback {
            override fun doFrame(frameTimeNanos: Long) {
                if (isRendering) {
                    val dt = (frameTimeNanos - lastFrameTimeNanos) / 1_000_000_000.0
                    lastFrameTimeNanos = frameTimeNanos

                    performReshapeIfNeeded()
                    paperLib.paperRenderFrame()

                    Choreographer.getInstance().postFrameCallback(this)
                }
            }
        }
        Choreographer.getInstance().postFrameCallback(callback)
    }

    private fun stopRenderLoop() {
        isRendering = false
    }

    private fun logIme(msg: String) {
        Log.d("NOAT/IME", msg)
    }

    // Custom InputConnection that forwards all text changes to native.
    inner class PaperInputConnection(private val targetView: View, private val fullEditor: Boolean) : BaseInputConnection(targetView, fullEditor) {

        override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
            if (text == null) return false
            val str = text.toString()
            logIme("commitText: '$str', cursor=$newCursorPosition")
            
            // Forward to native.
            paperLib.paperTextInsert(str)
            
            // Sync Kotlin state from native.
            syncFromNative()
            needsReshape = true
            return true
        }

        override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
            logIme("deleteSurroundingText: before=$beforeLength, after=$afterLength")
            if (beforeLength > 0) {
                repeat(beforeLength) { paperLib.paperTextBackspace() }
            }
            if (afterLength > 0) {
                repeat(afterLength) { paperLib.paperTextDeleteForward() }
            }
            syncFromNative()
            needsReshape = true
            return true
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean {
            if (event.action == KeyEvent.ACTION_DOWN) {
                when (event.keyCode) {
                    KeyEvent.KEYCODE_DEL -> {
                        if (event.isShiftPressed) {
                            paperLib.paperTextDeleteForward()
                        } else {
                            commitBackspace()
                        }
                        return true
                    }
                    KeyEvent.KEYCODE_ENTER -> {
                        commitEnter()
                        return true
                    }
                    KeyEvent.KEYCODE_DPAD_LEFT -> {
                        paperLib.paperTextMoveLeft()
                        syncFromNative()
                        needsReshape = true
                        return true
                    }
                    KeyEvent.KEYCODE_DPAD_RIGHT -> {
                        paperLib.paperTextMoveRight()
                        syncFromNative()
                        needsReshape = true
                        return true
                    }
                    KeyEvent.KEYCODE_DPAD_UP -> {
                        paperLib.paperTextMoveUp()
                        syncFromNative()
                        needsReshape = true
                        return true
                    }
                    KeyEvent.KEYCODE_DPAD_DOWN -> {
                        paperLib.paperTextMoveDown()
                        syncFromNative()
                        needsReshape = true
                        return true
                    }
                    KeyEvent.KEYCODE_MOVE_HOME -> {
                        paperLib.paperTextMoveToLineStart()
                        syncFromNative()
                        needsReshape = true
                        return true
                    }
                    KeyEvent.KEYCODE_MOVE_END -> {
                        paperLib.paperTextMoveToLineEnd()
                        syncFromNative()
                        needsReshape = true
                        return true
                    }
                }
            }
            return super.sendKeyEvent(event)
        }

        override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean {
            if (text == null) {
                paperLib.paperTextClearComposing()
            } else {
                val str = text.toString()
                logIme("setComposingText: '$str', cursor=$newCursorPosition")
                paperLib.paperTextSetComposing(str)
            }
            return true
        }

        override fun finishComposingText(): Boolean {
            paperLib.paperTextClearComposing()
            syncFromNative()
            needsReshape = true
            return true
        }

        override fun getTextBeforeCursor(n: Int, flags: Int): CharSequence? {
            val start = max(0, documentCursor - n)
            return documentText.substring(start, documentCursor)
        }

        override fun getTextAfterCursor(n: Int, flags: Int): CharSequence? {
            val end = min(documentText.length, documentCursor + n)
            return documentText.substring(documentCursor, end)
        }

        override fun getSelectedText(flags: Int): CharSequence? {
            if (documentSelectionStart != documentSelectionEnd) {
                val start = min(documentSelectionStart, documentSelectionEnd)
                val end = max(documentSelectionStart, documentSelectionEnd)
                return documentText.substring(start, end)
            }
            return null
        }

        override fun performEditorAction(actionId: Int): Boolean {
            if (actionId == EditorInfo.IME_ACTION_DONE ||
                actionId == EditorInfo.IME_ACTION_NEXT ||
                actionId == EditorInfo.IME_ACTION_UNSPECIFIED
            ) {
                commitEnter()
                return true
            }
            return super.performEditorAction(actionId)
        }
    }

    enum class PaperMaterialPresets {
        StandardNotebook,
        PremiumWriting,
        Printer,
        Recycled,
        Watercolor,
        Cotton,
        Handmade,
        RoughTextured,
        Parchment;
    }
}

val PaperSizes = listOf(
    PaperSize("A3",   "A3",   297f, 420f),
    PaperSize("A4",   "A4",   210f, 297f),
    PaperSize("A5",   "A5",   148f, 210f),
    PaperSize("A6",   "A6",   105f, 148f),
    PaperSize("B5",   "B5",   176f, 250f),
    PaperSize("LETTER", "Letter", 215.9f, 279.4f),
    PaperSize("LEGAL",  "Legal",  215.9f, 355.6f),
)

val DefaultPaperSizeId = "A4"

data class PaperSize(
    val id: String,
    val name: String,
    val widthMm: Float,
    val heightMm: Float
) {
    val aspectRatio: Float
        get() = widthMm / heightMm
}