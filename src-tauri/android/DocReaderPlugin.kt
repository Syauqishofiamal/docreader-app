// Copied into the generated Android project by CI (see .github/workflows/android.yml).
// - pickFile: the system file picker, asking for lasting read access so the
//   file can be opened again from Recent (releaseUri gives it back).
// - displayName: the picker and other apps hand DocReader a content://
//   address such as ".../document/192486"; this asks Android for the real name.
// - The page follows the phone's font size (Settings > Display > Font size).
// - cacheCopy: copies a picked or shared file into the app's private cache, so
//   the reader gets a real file. Some sources (cloud drives, file managers,
//   download folders) hand over a one-way stream or nothing a file can be
//   opened from; reading it once into a private copy works for all of them.
//   Only one copy is kept: each new one removes the last.
// - safeInsets: the size of the phone's status and navigation bars and any
//   notch, for WebView versions that don't pass them to the page themselves.
// - setFullscreen: hides the phone's status and navigation bars while a
//   picture or slide is shown full screen (a swipe from the edge shows them
//   for a moment, as in photo apps), and shows them again after.
package com.syauqi.docreader

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.WebView
import androidx.core.view.ViewCompat
import androidx.activity.result.ActivityResult
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.FileNotFoundException
import kotlin.math.roundToInt

@InvokeArg
class UriArgs {
  lateinit var uri: String
}

@InvokeArg
class CopyArgs {
  lateinit var uri: String
  var max: Long = 0
}

@InvokeArg
class FullscreenArgs {
  var on: Boolean = false
}

@TauriPlugin
class DocReaderPlugin(private val activity: Activity) : Plugin(activity) {
  override fun load(webView: WebView) {
    super.load(webView)
    // A WebView keeps text at 100% whatever the phone's font size is; follow it.
    // (Display size needs nothing: it already changes the page's pixel density.)
    val scale = activity.resources.configuration.fontScale
    webView.settings.textZoom = (scale * 100).roundToInt().coerceIn(85, 200)
  }

  @Command
  fun pickFile(invoke: Invoke) {
    val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
      addCategory(Intent.CATEGORY_OPENABLE)
      type = "*/*"
      addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
    }
    startActivityForResult(invoke, intent, "pickResult")
  }

  @ActivityCallback
  fun pickResult(invoke: Invoke, result: ActivityResult) {
    val reply = JSObject()
    val uri = if (result.resultCode == Activity.RESULT_OK) result.data?.data else null
    if (uri != null) {
      try {
        // Lasting read access, so Recent can open it again after a restart.
        activity.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
      } catch (e: Exception) {
        // Some places don't allow it; the file still opens now.
      }
      reply.put("uri", uri.toString())
    }
    invoke.resolve(reply)
  }

  @Command
  fun releaseUri(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(UriArgs::class.java)
      activity.contentResolver.releasePersistableUriPermission(Uri.parse(args.uri), Intent.FLAG_GRANT_READ_URI_PERMISSION)
    } catch (e: Exception) {
      // Already given back, or never held.
    }
    invoke.resolve()
  }

  @Command
  fun displayName(invoke: Invoke) {
    var name: String? = null
    try {
      val args = invoke.parseArgs(UriArgs::class.java)
      val uri = Uri.parse(args.uri)
      if (uri.scheme == "content") {
        activity.contentResolver
          .query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
          ?.use { cursor ->
            val column = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
            if (column >= 0 && cursor.moveToFirst()) name = cursor.getString(column)
          }
      }
    } catch (e: Exception) {
      // No name is fine: the app falls back to one taken from the address.
      name = null
    }
    val result = JSObject()
    result.put("name", name)
    invoke.resolve(result)
  }

  @Command
  fun setFullscreen(invoke: Invoke) {
    val on = try {
      invoke.parseArgs(FullscreenArgs::class.java).on
    } catch (e: Exception) {
      false
    }
    activity.runOnUiThread {
      try {
        val window = activity.window
        val controller = WindowCompat.getInsetsController(window, window.decorView)
        if (on) {
          controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
          controller.hide(WindowInsetsCompat.Type.systemBars())
        } else {
          controller.show(WindowInsetsCompat.Type.systemBars())
        }
      } catch (e: Exception) {
        // Full screen is a nicety: the picture still shows without it.
      }
      invoke.resolve()
    }
  }

  @Command
  fun cacheCopy(invoke: Invoke) {
    val args = try {
      invoke.parseArgs(CopyArgs::class.java)
    } catch (e: Exception) {
      val reply = JSObject()
      reply.put("error", "failed")
      invoke.resolve(reply)
      return
    }
    // Off the main thread: a big file or a slow source takes a while.
    Thread {
      val reply = JSObject()
      val dir = File(activity.cacheDir, "open")
      val out = File(dir, "doc-" + System.nanoTime())
      try {
        dir.mkdirs()
        dir.listFiles()?.forEach { it.delete() }
        val input = activity.contentResolver.openInputStream(Uri.parse(args.uri))
        if (input == null) {
          reply.put("error", "missing")
        } else {
          var total = 0L
          var tooBig = false
          input.use { ins ->
            out.outputStream().use { os ->
              val buf = ByteArray(256 * 1024)
              while (true) {
                val n = ins.read(buf)
                if (n < 0) break
                total += n
                if (total > args.max) {
                  tooBig = true
                  break
                }
                os.write(buf, 0, n)
              }
            }
          }
          if (tooBig) {
            out.delete()
            reply.put("error", "too_large")
          } else {
            reply.put("path", out.absolutePath)
          }
        }
      } catch (e: SecurityException) {
        out.delete()
        reply.put("error", "no_access")
      } catch (e: FileNotFoundException) {
        out.delete()
        reply.put("error", "missing")
      } catch (e: Exception) {
        out.delete()
        reply.put("error", "failed")
      }
      invoke.resolve(reply)
    }.start()
  }

  @Command
  fun safeInsets(invoke: Invoke) {
    activity.runOnUiThread {
      val reply = JSObject()
      try {
        val insets = ViewCompat.getRootWindowInsets(activity.window.decorView)
        if (insets != null) {
          val density = activity.resources.displayMetrics.density
          val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
          reply.put("top", (bars.top / density).toDouble())
          reply.put("right", (bars.right / density).toDouble())
          reply.put("bottom", (bars.bottom / density).toDouble())
          reply.put("left", (bars.left / density).toDouble())
        }
      } catch (e: Exception) {
        // No sizes: the page keeps the WebView's own.
      }
      invoke.resolve(reply)
    }
  }
}
