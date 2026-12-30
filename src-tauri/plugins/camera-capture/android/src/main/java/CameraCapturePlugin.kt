package com.checkflat.cameracapture

import android.app.Activity
import android.app.Application
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.MediaStore
import android.util.Log
import android.provider.OpenableColumns
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResult
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.core.app.ShareCompat
import androidx.core.content.FileProvider
import androidx.core.content.pm.PackageInfoCompat
import androidx.exifinterface.media.ExifInterface
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * The app's Android bridge: system camera (`capture`), system Photo Picker (`pickImage`, no
 * storage permission), display names of picked files, opening and sharing the report
 * (`viewPdf`, `sharePdf`) and the installed version (`appVersion`). Both image commands resolve
 * the path of a file in the app cache, or no path when the user cancelled; HEIC/HEIF is converted
 * to JPEG here because the Rust decoder cannot read it. The capture and the report go through the
 * plugin's own [CaptureFileProvider] (authority "<applicationId>.cameracapture", declared in this
 * plugin's manifest; cache `captures/` and `reports/` only, D-022, D-028).
 */
@InvokeArg
class DisplayNameArgs {
    var uri: String? = null
}

@InvokeArg
class CaptureArgs {
    var form: String? = null
}

@InvokeArg
class ForgetArgs {
    var path: String? = null
}

@InvokeArg
class PdfArgs {
    var path: String? = null
    var title: String? = null
}

/**
 * A failure of the pick that the app has a message for. The `code` travels with the rejection
 * (`invoke.reject(message, code)`), through the plugin's Rust error to the page, which translates it
 * (src/lib/errors.ts, src/lib/pluginError.ts). Anything else the pick throws has no code and shows
 * as the generic error, its text going to dev.log.
 */
private class PickFailure(val code: String, message: String) : java.io.IOException(message)

@TauriPlugin
class CameraCapturePlugin(private val activity: Activity) : Plugin(activity) {
    /** The file the open camera writes to; null when no capture is live in this process. */
    private var pendingFile: File? = null

    private val main = Handler(Looper.getMainLooper())

    // One camera or picker call at a time, and none of them may stay open for good (ResultSlot).
    private val slot = ResultSlot(LOST_RESULT_GRACE_MS) { ms, run -> main.postDelayed(run, ms) }

    /**
     * The app's activity as it is now. `activity` is the first one of the process: Android can
     * destroy it behind the camera and make another in the same process, and Tauri keeps the first
     * one's result launcher, which then neither receives the result nor opens anything again (D-036).
     */
    private var host: Activity = activity

    init {
        activity.application.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            private fun ours(a: Activity) = a.javaClass == activity.javaClass
            override fun onActivityCreated(a: Activity, state: Bundle?) { if (ours(a)) host = a }
            override fun onActivityStarted(a: Activity) {}
            override fun onActivityResumed(a: Activity) { if (a === host) slot.resumed() }
            override fun onActivityPaused(a: Activity) { if (a === host) slot.paused() }
            override fun onActivityStopped(a: Activity) {}
            override fun onActivitySaveInstanceState(a: Activity, state: Bundle) {}
            override fun onActivityDestroyed(a: Activity) { if (a === host) slot.destroyed() }
        })
    }

    /**
     * Starts `intent` from the live activity and hands its result to `onResult`, or calls `onLost`
     * when it is not coming ([ResultSlot]); exactly one of the two, once. A call that cannot start
     * rejects, by `noApp` when no app takes the intent. Each call has its own launcher, so a late
     * result can never be taken for the next call's.
     */
    private fun launchForResult(invoke: Invoke, intent: Intent, noApp: () -> Unit, onLost: () -> Unit, onResult: (ActivityResult) -> Unit) {
        var launcher: ActivityResultLauncher<Intent>? = null
        val call = slot.begin {
            launcher?.unregister()
            onLost()
        }
        if (call == null) {
            Log.w(TAG, "rejected (in progress)")
            invoke.reject("capture already in progress")
            return
        }
        try {
            launcher = (host as ComponentActivity).activityResultRegistry.register("checkflat-${SystemClock.elapsedRealtimeNanos()}", StartActivityForResult()) { result ->
                if (slot.settle(call)) {
                    launcher?.unregister()
                    onResult(result)
                }
            }
            launcher.launch(intent)
        } catch (e: Exception) {
            slot.settle(call)
            launcher?.unregister()
            pendingFile?.let { pending.forget(it.absolutePath) }
            pendingFile = null
            Log.w(TAG, "could not start ${intent.action}", e)
            if (e is ActivityNotFoundException) noApp() else invoke.reject(e.message ?: e.toString())
        }
    }

    /**
     * Display name of a picked file (content:// via ContentResolver, file:// via the path).
     * Runs off the main thread: a remote document provider can block. Resolves { name: String? }.
     */
    @Command
    fun displayName(invoke: Invoke) {
        val uriStr = invoke.parseArgs(DisplayNameArgs::class.java).uri
        if (uriStr.isNullOrBlank()) {
            invoke.reject("uri is required")
            return
        }
        Thread {
            val name = try {
                resolveDisplayName(Uri.parse(uriStr))
            } catch (e: Exception) {
                null
            }
            val ret = JSObject()
            if (name != null) ret.put("name", name)
            invoke.resolve(ret)
        }.start()
    }

    private fun resolveDisplayName(uri: Uri): String? {
        val raw = when (uri.scheme) {
            "content" -> activity.contentResolver
                .query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { c ->
                    val idx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    if (idx >= 0 && c.moveToFirst()) c.getString(idx) else null
                }
            "file" -> uri.path?.let { File(it).name }
            else -> null
        } ?: return null
        val cleaned = raw.replace(Regex("[\\p{Cntrl}/\\\\]"), "").trim().take(200)
        return cleaned.ifEmpty { null }
    }

    @Command
    fun capture(invoke: Invoke) {
        if (slot.busy) {
            Log.w(TAG, "capture: rejected (in progress)")
            invoke.reject("capture already in progress")
            return
        }
        val form = invoke.parseArgs(CaptureArgs::class.java).form ?: ""
        purgeOldCache()
        val dir = File(activity.cacheDir, CAPTURES).apply { mkdirs() }
        val stamp = SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date())
        val file = File(dir, "IMG_$stamp.jpg")
        val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.$PROVIDER_SUFFIX", file)

        val intent = Intent(MediaStore.ACTION_IMAGE_CAPTURE)
            .putExtra(MediaStore.EXTRA_OUTPUT, uri)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
        val page = host
        pendingFile = file
        // Persist the target before the camera opens: if Android kills this process while the
        // camera is in front, the photo still lands in this file and `pendingCaptures` finds it.
        // The form it is taken for goes with it: the photo returns to that one only (D-036).
        pending.add(file.absolutePath, form)
        val startedAt = SystemClock.elapsedRealtime()
        val after = { "after ${SystemClock.elapsedRealtime() - startedAt} ms" }
        Log.i(TAG, "capture: launching file=${file.name} api=${Build.VERSION.SDK_INT}")
        launchForResult(invoke, intent, noApp = { invoke.reject("no camera app available", NO_CAMERA_APP) }, onLost = {
            pendingFile = null
            Log.w(TAG, "capture: no result; exists=${file.exists()} bytes=${file.length()} ${after()}")
            // The photo may be there without its result: the page that asked for it takes it, if it
            // did not go with its activity. The note stays in any case: a photo not saved yet, or not
            // whole yet, is found when the page starts again (`pendingCaptures`).
            val taken = file.length() > 0L && page === host && !page.isDestroyed
            invoke.resolve(JSObject().apply { if (taken) put("path", file.absolutePath) })
        }) { result ->
            pendingFile = null
            Log.i(TAG, "capture: result code=${result.resultCode} exists=${file.exists()} bytes=${file.length()} ${after()}")
            // The photo stays noted until the page has stored it with its form and calls `forgetCapture`.
            val end = pending.ended(file.absolutePath, result.resultCode == Activity.RESULT_OK, file.length())
            if (end == PendingCaptures.End.CANCELLED) file.delete() // empty, if there at all
            invoke.resolve(JSObject().apply { if (end == PendingCaptures.End.TAKEN) put("path", file.absolutePath) })
        }
    }

    /** Synchronous writes (`commit`): the process may be gone a moment after the camera opens. */
    private val pending = PendingCaptures(object : PendingCaptures.Store {
        private fun prefs() = activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        override fun all() = prefs().all.mapNotNull { (k, v) -> (v as? String)?.let { k to it } }.toMap()
        override fun put(key: String, value: String) { prefs().edit().putString(key, value).commit() }
        override fun remove(key: String) { prefs().edit().remove(key).commit() }
    })

    private fun isCapture(file: File): Boolean =
        file.canonicalPath.startsWith(File(activity.cacheDir, CAPTURES).canonicalPath + File.separator)

    /**
     * The photos no form has stored: taken while the app was not running (Tauri drops the camera's
     * result when the process was recreated, but the file is on disk and `capture` noted its path and
     * form), without a result, or not processed yet when the app was closed. Resolves `{ captures: [{ path, form }] }`, oldest first, and takes nothing: a photo
     * is offered at every start until `forgetCapture`, and the startup cleaning of the cache keeps
     * it whatever its age (D-036). Entries without a photo are left out (the camera was closed without
     * one, or is still open), as is the capture that is live in this process.
     */
    @Command
    fun pendingCaptures(invoke: Invoke) {
        val captures = JSArray()
        for (c in pending.all()) {
            val file = File(c.path)
            if (file == pendingFile || !file.isFile || file.length() == 0L || !isCapture(file)) continue
            Log.i(TAG, "pending capture: ${file.name}")
            captures.put(JSObject().apply {
                put("path", c.path)
                put("form", c.form)
            })
        }
        invoke.resolve(JSObject().apply { put("captures", captures) })
    }

    /** The page has the photo stored with an observation, or the user gave it up: its original goes. */
    @Command
    fun forgetCapture(invoke: Invoke) {
        val file = invoke.parseArgs(ForgetArgs::class.java).path?.let { File(it) }
        if (file != null && file != pendingFile && isCapture(file)) {
            pending.forget(file.path)
            file.delete()
        }
        invoke.resolve()
    }

    /** Photo Picker (Android 11+; backported by Play services; ACTION_OPEN_DOCUMENT fallback). */
    @Command
    fun pickImage(invoke: Invoke) {
        if (slot.busy) {
            invoke.reject("capture already in progress")
            return
        }
        purgeOldCache()
        val request = PickVisualMediaRequest.Builder().setMediaType(PickVisualMedia.ImageOnly).build()
        val intent = PickVisualMedia().createIntent(activity, request)
        Log.i(TAG, "pick: launching ${intent.action} (API ${Build.VERSION.SDK_INT})")
        launchForResult(invoke, intent, noApp = { invoke.reject("no photo picker available", NO_PHOTO_PICKER) }, onLost = {
            Log.w(TAG, "pick: no result; settling as cancelled")
            invoke.resolve(JSObject())
        }) { result -> picked(invoke, result) }
    }

    private fun picked(invoke: Invoke, result: ActivityResult) {
        val uri = PickVisualMedia().parseResult(result.resultCode, result.data)
        Log.i(TAG, "pick: result code=${result.resultCode} uri=${uri != null}")
        if (uri == null) {
            invoke.resolve(JSObject()) // cancelled: no path
            return
        }
        // Copy and convert off the main thread: a large photo or a cloud-backed provider can be slow.
        Thread {
            try {
                val dir = File(activity.cacheDir, PICKS).apply { mkdirs() }
                val copy = File(dir, "PICK_${System.currentTimeMillis()}.img")
                try {
                    activity.contentResolver.openInputStream(uri)?.use { input ->
                        copy.outputStream().use { input.copyTo(it) }
                    } ?: throw java.io.IOException("no stream")
                } catch (e: Exception) {
                    // A cloud-only item while offline, a provider that went away, a revoked grant.
                    throw PickFailure(SOURCE_UNREADABLE, "cannot open $uri: ${e.message}")
                }
                val ready = prepare(copy)
                invoke.resolve(JSObject().apply { put("path", ready.absolutePath) })
            } catch (e: PickFailure) {
                Log.w(TAG, "pick: failed (${e.code})", e)
                invoke.reject(e.message ?: e.code, e.code)
            } catch (e: Exception) {
                Log.w(TAG, "pick: failed", e)
                invoke.reject(e.message ?: e.toString())
            }
        }.start()
    }

    private fun isHeif(f: File): Boolean {
        val head = ByteArray(12)
        val n = f.inputStream().use { it.read(head) }
        if (n < 12 || String(head, 4, 4, Charsets.US_ASCII) != "ftyp") return false
        return String(head, 8, 4, Charsets.US_ASCII) in HEIF_BRANDS
    }

    /**
     * HEIC/HEIF → JPEG (decoder applies the orientation; sampled so the long side stays ≥ 1600 px;
     * the capture time is copied into the JPEG's EXIF, where the Rust side reads it). Any other
     * format is returned untouched: Rust reads JPEG, PNG and WebP and their EXIF itself.
     */
    private fun prepare(file: File): File {
        if (!isHeif(file)) return file
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P) {
            file.delete()
            throw PickFailure(IMAGE_UNSUPPORTED, "HEIF needs Android 9 or newer")
        }
        val out = File(file.parentFile, file.nameWithoutExtension + ".jpg")
        try {
            val bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, info, _ ->
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                val longSide = maxOf(info.size.width, info.size.height)
                var sample = 1
                while (longSide / (sample * 2) >= TARGET_LONG_SIDE) sample *= 2
                if (sample > 1) decoder.setTargetSampleSize(sample)
            }
            out.outputStream().use { bitmap.compress(Bitmap.CompressFormat.JPEG, 92, it) }
            bitmap.recycle()
            copyCaptureTime(file, out)
        } catch (e: Exception) {
            out.delete()
            throw PickFailure(UNREADABLE_IMAGE, e.message ?: e.toString())
        } finally {
            file.delete()
        }
        return out
    }

    private fun copyCaptureTime(from: File, to: File) {
        try {
            val src = ExifInterface(from)
            val time = src.getAttribute(ExifInterface.TAG_DATETIME_ORIGINAL) ?: src.getAttribute(ExifInterface.TAG_DATETIME)
            if (time == null) return
            val dst = ExifInterface(to)
            dst.setAttribute(ExifInterface.TAG_DATETIME_ORIGINAL, time)
            src.getAttribute(ExifInterface.TAG_OFFSET_TIME_ORIGINAL)?.let { dst.setAttribute(ExifInterface.TAG_OFFSET_TIME_ORIGINAL, it) }
            dst.saveAttributes()
        } catch (e: Exception) {
            // No capture time is not an error: the Rust side falls back to the import time.
        }
    }

    /**
     * Opens a report copy in a PDF viewer: `ACTION_VIEW` with its FileProvider content URI, type
     * `application/pdf` and a temporary read grant (FLAG_GRANT_READ_URI_PERMISSION; "Grant URI access"
     * in https://developer.android.com/training/package-visibility/use-cases, and the FileProvider
     * reference, https://developer.android.com/reference/androidx/core/content/FileProvider). The
     * viewer is not looked up first: since Android 11, package visibility filters what
     * `resolveActivity` sees, and the documented way is to start the intent and catch
     * ActivityNotFoundException (same use-cases page). That case rejects with code `no_app`.
     * `path` must be a file under `cacheDir/reports/` (the Rust side copies the report there).
     */
    @Command
    fun viewPdf(invoke: Invoke) {
        val file = reportCopy(invoke, invoke.parseArgs(PdfArgs::class.java)) ?: return
        val intent = Intent(Intent.ACTION_VIEW)
            .setDataAndType(uriFor(file), PDF)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        launch(invoke, "view", intent, file)
    }

    /**
     * Shares a report copy, or an exported project (`.zip`, D-035, in the same cache folder),
     * through the system share sheet (https://developer.android.com/training/sharing/send,
     * "Send binary content"). ShareCompat puts the stream into ClipData and adds the read grant
     * (androidx.core 1.5.0, https://developer.android.com/jetpack/androidx/releases/core), and
     * `Intent.createChooser` carries both onto the chooser intent, so the app picked there can read
     * the URI (https://developer.android.com/reference/android/content/Intent#createChooser(android.content.Intent,%20java.lang.CharSequence)).
     * The recipient sees the copy's file name (FileProvider's DISPLAY_NAME). `title` is shown by
     * choosers that use it (Android's own share sheet ignores it for ACTION_SEND).
     */
    @Command
    fun sharePdf(invoke: Invoke) {
        val args = invoke.parseArgs(PdfArgs::class.java)
        val file = reportCopy(invoke, args) ?: return
        val chooser = ShareCompat.IntentBuilder(activity)
            .setType(if (file.extension == "zip") ZIP else PDF)
            .setStream(uriFor(file))
            .setChooserTitle(args.title ?: "")
            .createChooserIntent()
        launch(invoke, "share", chooser, file)
    }

    /** The installed versionName and versionCode (the CI run number, D-021), for the About line. */
    @Command
    fun appVersion(invoke: Invoke) {
        val info = activity.packageManager.getPackageInfo(activity.packageName, 0)
        invoke.resolve(JSObject().apply {
            put("versionName", info.versionName ?: "")
            put("versionCode", PackageInfoCompat.getLongVersionCode(info))
        })
    }

    /**
     * Sends the app's task to the background as Home does, instead of finishing the activity (D-029):
     * Back on the Projects screen while a report is being generated. Finishing the activity ends the
     * process, and the run with it; in the background the run goes on and the card shows the result
     * on return.
     */
    @Command
    fun moveTaskToBack(invoke: Invoke) {
        activity.moveTaskToBack(true)
        invoke.resolve()
    }

    /** The file `args.path` names, if it is a regular file under `cacheDir/reports/`; rejects otherwise. */
    private fun reportCopy(invoke: Invoke, args: PdfArgs): File? {
        val file = try {
            args.path?.let { File(it).canonicalFile }
        } catch (e: java.io.IOException) {
            null
        }
        val root = File(activity.cacheDir, REPORTS).canonicalPath + File.separator
        if (file == null || !file.path.startsWith(root) || !file.isFile) {
            Log.w(TAG, "report: refused path ${args.path}")
            invoke.reject("not a report copy", "invalid_path")
            return null
        }
        return file
    }

    private fun uriFor(file: File): Uri = FileProvider.getUriForFile(activity, "${activity.packageName}.$PROVIDER_SUFFIX", file)

    private fun launch(invoke: Invoke, what: String, intent: Intent, file: File) {
        activity.runOnUiThread {
            try {
                activity.startActivity(intent)
                Log.i(TAG, "$what: started for ${file.name} (${file.length()} bytes)")
                invoke.resolve()
            } catch (e: ActivityNotFoundException) {
                Log.w(TAG, "$what: no app for ${file.extension}")
                invoke.reject("no app to $what a ${file.extension}", NO_APP)
            }
        }
    }

    /**
     * Drops cache copies older than a day (the Rust side has long since staged them), as the app does
     * at startup (`cache::purge_originals`), except a capture still waiting to be recovered.
     */
    private fun purgeOldCache() {
        val cutoff = System.currentTimeMillis() - 24L * 3600 * 1000
        val waiting = pending.all().map { it.path }
        for (name in arrayOf(CAPTURES, PICKS)) {
            File(activity.cacheDir, name).listFiles()?.forEach { f ->
                if (f.isFile && f.lastModified() < cutoff && f.absolutePath !in waiting) f.delete()
            }
        }
    }

    private companion object {
        const val TAG = "CheckflatPick"
        const val LOST_RESULT_GRACE_MS = 1500L
        const val PREFS = "camera-capture"
        const val PROVIDER_SUFFIX = "cameracapture"
        const val CAPTURES = "captures"
        const val PICKS = "picks"
        // Report copies made by the Rust side (`reports::share_copy`); `reports/` in camera_capture_paths.xml.
        const val REPORTS = "reports"
        const val PDF = "application/pdf"
        const val ZIP = "application/zip"
        const val NO_APP = "no_app"
        // Codes of the rejections the app translates (src/lib/pluginError.ts keeps the list).
        const val NO_CAMERA_APP = "no_camera_app"
        const val NO_PHOTO_PICKER = "no_photo_picker"
        const val SOURCE_UNREADABLE = "source_unreadable"
        const val IMAGE_UNSUPPORTED = "image_unsupported"
        const val UNREADABLE_IMAGE = "unreadable_image"
        const val TARGET_LONG_SIDE = 1600
        // Keep in step with `is_heif` in crates/checkflat-core/src/photos.rs.
        val HEIF_BRANDS = setOf("heic", "heix", "hevc", "hevx", "hevm", "hevs", "heim", "heis", "mif1", "mif2", "msf1")
    }
}
