package com.omidos.fluxzip

import android.content.res.Configuration
import android.graphics.Color
import android.os.Bundle
import android.view.View
import android.view.WindowManager
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.core.graphics.ColorUtils
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.doOnAttach
import androidx.webkit.WebMessageCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import kotlin.math.max

/** Own the Android system-bar safe area, rather than relying on WebView's CSS
 * env(safe-area-inset-*) values, which can be zero on an edge-to-edge activity.
 *
 * The ContentFrameLayout is the parent of the Tauri/Wry WebView. Reserving the
 * actual OS insets there constrains every app screen, full-screen file picker,
 * and dialog to the safe viewport without a guessed status/navigation height.
 */
class MainActivity : TauriActivity() {
    private var webSurface: Int? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        // Tauri's generated activity already uses edge-to-edge; keep that behavior
        // on older Android and on API 35+ where edge-to-edge is enforced.
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        val content = findViewById<View>(android.R.id.content)
        val paddingLeft = content.paddingLeft
        val paddingTop = content.paddingTop
        val paddingRight = content.paddingRight
        val paddingBottom = content.paddingBottom
        ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
            // Include side-mounted navigation bars and landscape display cutouts.
            val bars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
            )
            val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
            // IME and navigation-bar areas overlap; never add them together.
            view.setPadding(
                paddingLeft + max(bars.left, ime.left),
                paddingTop + max(bars.top, ime.top),
                paddingRight + max(bars.right, ime.right),
                paddingBottom + max(bars.bottom, ime.bottom)
            )
            // The child WebView has already been laid out in the safe area;
            // consuming the insets prevents a second pass applying them there.
            WindowInsetsCompat.CONSUMED
        }
        content.doOnAttach { ViewCompat.requestApplyInsets(it) }
        applyBarSurface()
    }

    override fun onResume() {
        super.onResume()
        // Returning from Android's system file picker/settings may change insets.
        findViewById<View>(android.R.id.content)?.let { ViewCompat.requestApplyInsets(it) }
        applyBarSurface()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        findViewById<View>(android.R.id.content)?.let { ViewCompat.requestApplyInsets(it) }
        applyBarSurface()
    }

    override fun onWebViewCreate(webView: WebView) {
        super.onWebViewCreate(webView)
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) return
        // Only the packaged app origin may update the surface tint. This small
        // bridge accepts a color only; it exposes no storage, shell or other APIs.
        val localOrigins = setOf("http://tauri.localhost", "https://tauri.localhost")
        WebViewCompat.addWebMessageListener(webView, "FluxZipSystemBars", localOrigins) {
                _, message, sourceOrigin, isMainFrame, _ ->
            if (isMainFrame && sourceOrigin.toString().trimEnd('/') in localOrigins &&
                message.type == WebMessageCompat.TYPE_STRING) {
                val surface = message.data
                if (surface != null && surface.matches(Regex("#[0-9a-fA-F]{6}"))) {
                    webSurface = Color.parseColor(surface)
                    applyBarSurface()
                }
            }
        }
    }

    private fun applyBarSurface() {
        // Before the frontend loads, or on older WebViews, follow the OS theme.
        // The app then sends its resolved Material surface if a user selected a
        // different light/dark theme or enabled dynamic system palette colors.
        val darkSystem = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
            Configuration.UI_MODE_NIGHT_YES
        val surface = webSurface ?: Color.parseColor(if (darkSystem) "#121316" else "#F9F9FC")
        findViewById<View>(android.R.id.content)?.setBackgroundColor(surface)
        window.decorView.setBackgroundColor(surface)
        val darkIcons = ColorUtils.calculateLuminance(surface) > 0.179
        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = darkIcons
            isAppearanceLightNavigationBars = darkIcons
        }
        // Keep Android's native contrast scrims on devices/gesture modes where
        // the OS determines that a transparent system bar needs one.
    }
}
