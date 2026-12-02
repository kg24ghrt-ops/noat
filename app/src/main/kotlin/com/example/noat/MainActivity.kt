package com.example.noat

import android.content.Context
import android.os.Bundle
import android.util.Log
import android.view.View
import android.view.ViewTreeObserver
import android.view.Choreographer
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.widget.Button
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.updatePadding
import com.example.noat.R
import com.example.noat.input.EditorSnapshotPublisher
import com.example.noat.input.PaperEditText
import com.example.noat.PaperLib
import com.google.android.material.floatingactionbutton.FloatingActionButton
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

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

    // Document text (mirrored from native via snapshot). Source of truth for shaping.
    private var documentText = ""

    // Snapshot publisher
    private lateinit var snapshotPublisher: EditorSnapshotPublisher

    // Shaped run results (from native)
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
    private var lastCaretVisible = false
    private var firstFrame = true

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
        imeInput.inputType = android.text.InputType.TYPE_CLASS_TEXT or
            android.text.InputType.TYPE_TEXT_FLAG_MULTI_LINE or
            android.text.InputType.TYPE_TEXT_FLAG_IME_MULTI_LINE
        imeInput.imeOptions = android.view.inputmethod.EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            android.view.inputmethod.EditorInfo.IME_FLAG_NO_FULLSCREEN

        // Initialize snapshot publisher (runs JNI on UI thread to avoid races with the render loop).
        snapshotPublisher = EditorSnapshotPublisher(
            paperLib,
            CoroutineScope(Dispatchers.Main)
        ) { snapshot ->
            documentText = snapshot.text
            needsReshape = true
        }
        imeInput.setSnapshotPublisher(snapshotPublisher, CoroutineScope(Dispatchers.Main))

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
            override fun onWindowAttached() {
                viewAttached = true
                logIme("IME input attached to window")
                maybeShowIme()
            }
            override fun onWindowDetached() {
                viewAttached = false
                logIme("IME input detached from window")
            }
        })

        // Track focus changes
        imeInput.setOnFocusChangeListener { _, hasFocus ->
            logIme("IME input focus changed: hasFocus=$hasFocus")
        }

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
        val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as android.view.inputmethod.InputMethodManager
        val focused = imeInput.requestFocus()
        val shown = imm.showSoftInput(imeInput, android.view.inputmethod.InputMethodManager.SHOW_IMPLICIT)
        imeRequested = true
        logIme("showSoftInput: focused=$focused, shown=$shown")
    }

    private fun hideIme() {
        val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as android.view.inputmethod.InputMethodManager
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

    private fun performReshapeIfNeeded() {
        if (!needsReshape) return
        needsReshape = false

        val useMyanmar = documentText.any { it.code > 0x7F }
        val fontName = if (useMyanmar) "fonts/NotoSansMyanmar-VF.ttf" else "fonts/PatrickHand-Regular.ttf"
        val script = if (useMyanmar) "Mymr" else "latn"
        val language = if (useMyanmar) "my" else "en"

        val json = paperLib.paperShapeText(fontName, documentText, 24.0f, "ltr", script, language)
        parseShapedRun(json)

        val glyphIds = shapedGlyphIds.distinct().toIntArray()
        if (glyphIds.isNotEmpty()) {
            val atlasJson = paperLib.paperTextPrepareAtlas(glyphIds, 24.0f, 4, fontName)
            parseAtlasMeta(atlasJson)
        }

        // Build instances once, now that atlas rects are known.
        buildGpuInstances()

        paperLib.paperTextUploadInstances(gpuInstances, gpuInstanceCount)
        paperLib.paperTextSetAtlas()
    }

    private fun parseShapedRun(json: String) {
        try {
            val obj = JSONObject(json)
            shapedClusterCount = obj.optInt("cluster_count", 0)

            val glyphs = obj.optJSONArray("glyphs")
            val count = if (glyphs != null) glyphs.length() else 0
            shapedGlyphCount = count

            shapedGlyphIds = IntArray(count)
            shapedXPos = FloatArray(count)
            shapedYPos = FloatArray(count)
            shapedXAdvance = FloatArray(count)
            shapedClusterIds = IntArray(count)

            for (i in 0 until count) {
                val g = glyphs.getJSONObject(i)
                shapedGlyphIds[i] = g.optInt("glyph_id", 0)
                shapedXPos[i] = g.optDouble("x_pos", 0.0).toFloat()
                shapedYPos[i] = g.optDouble("y_pos", 0.0).toFloat()
                shapedXAdvance[i] = g.optDouble("x_advance", 0.0).toFloat()
                shapedClusterIds[i] = g.optInt("cluster_id", 0)
            }
        } catch (e: Exception) {
            Log.e("NOAT/IME", "Failed to parse shaped run JSON", e)
            shapedGlyphCount = 0
            shapedClusterCount = 0
            shapedGlyphIds = IntArray(0)
            shapedXPos = FloatArray(0)
            shapedYPos = FloatArray(0)
            shapedXAdvance = FloatArray(0)
            shapedClusterIds = IntArray(0)
        }
    }

    private data class AtlasGlyphEntry(
        val gid: Int, val x: Int, val y: Int, val w: Int, val h: Int,
        val advanceX: Float, val bearingX: Float
    )

    private fun parseAtlasMeta(json: String) {
        try {
            val obj = JSONObject(json)
            atlasWidth = obj.optInt("atlas_width", 0)
            atlasHeight = obj.optInt("atlas_height", 0)

            val entries = obj.optJSONArray("entries")
            atlasGlyphs = mutableListOf()
            if (entries != null) {
                for (i in 0 until entries.length()) {
                    val e = entries.getJSONObject(i)
                    atlasGlyphs += AtlasGlyphEntry(
                        e.optInt("glyph_id", 0),
                        e.optInt("atlas_x", 0),
                        e.optInt("atlas_y", 0),
                        e.optInt("atlas_w", 0),
                        e.optInt("atlas_h", 0),
                        e.optDouble("advance_x", 0.0).toFloat(),
                        e.optDouble("bearing_x", 0.0).toFloat()
                    )
                }
            }
        } catch (e: Exception) {
            Log.e("NOAT/IME", "Failed to parse atlas metadata JSON", e)
            atlasWidth = 0
            atlasHeight = 0
            atlasGlyphs = mutableListOf()
        }
    }

    private fun buildGpuInstances() {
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
                val ux = if (ag != null) ag.x.toFloat() / atlasWidth.coerceAtLeast(1).toFloat() else 0f
                val uy = if (ag != null) ag.y.toFloat() / atlasHeight.coerceAtLeast(1).toFloat() else 0f
                val uw = if (ag != null) ag.w.toFloat() / atlasWidth.coerceAtLeast(1).toFloat() else 1f
                val uh = if (ag != null) ag.h.toFloat() / atlasHeight.coerceAtLeast(1).toFloat() else 1f

                // 16-float glyph instance, matching Rust SdfGlyphInstance:
                // [pos_x, pos_y, scale_x, scale_y, color_r, color_g, color_b, color_a,
                //  rotation, cluster_id, uv_x, uv_y, uv_w, uv_h, pad0, pad1]
                instances += gx
                instances += gy
                instances += aw
                instances += ah
                instances += 0f // color_r
                instances += 0f // color_g
                instances += 0f // color_b
                instances += 1f // color_a
                instances += 0f // rotation
                instances += shapedClusterIds[clusterIdx].toFloat()
                instances += ux
                instances += uy
                instances += uw
                instances += uh
                instances += 0f // pad0
                instances += 0f // pad1

                lineX += clusterAdvance
                clusterIdx++
                clustersOnLine++
            }

            baselineY += ruleGapPx
            lineIdx++
        }

        gpuInstances = instances.toFloatArray()
        // The uploaded instance count equals the actual number of instances built,
        // not the original shaped glyph count (which may differ if some glyphs
        // were dropped or clamped).
        gpuInstanceCount = clusterIdx
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        val surface = holder.surface
        if (surface.isValid) {
            val initOk = paperLib.paperInitWithSurface(surface)
            if (!initOk) {
                Log.e("NOAT/IME", "Failed to initialize native renderer")
            }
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
        firstFrame = true
        lastCaretVisible = false
        val callback = object : Choreographer.FrameCallback {
            override fun doFrame(frameTimeNanos: Long) {
                if (isRendering) {
                    val dt = (frameTimeNanos - lastFrameTimeNanos) / 1_000_000_000f
                    lastFrameTimeNanos = frameTimeNanos

                    var render = firstFrame
                    firstFrame = false

                    if (needsReshape) {
                        performReshapeIfNeeded()
                        render = true
                    }

                    val caretVisible = paperLib.paperCaretUpdate(dt)
                    val caretChanged = caretVisible != lastCaretVisible
                    lastCaretVisible = caretVisible
                    if (caretChanged) render = true

                    if (render) {
                        paperLib.paperRenderFrame()
                    }
                    // else: idle frame skipped (no GPU work)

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