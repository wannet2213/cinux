package com.cinux.linux.service

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import com.cinux.linux.MainActivity
import com.cinux.linux.bridge.AvfBackendBridge
import com.cinux.linux.bridge.TerAppNative

class VmForegroundService : Service() {
    companion object {
        private const val CHANNEL_ID = "cinux_vm_session"
        private const val NOTIF_ID = 1001
        private const val ACTION_START = "com.cinux.linux.action.START"
        private const val ACTION_STOP = "com.cinux.linux.action.STOP"
        private const val ACTION_TOGGLE_WAKELOCK = "com.cinux.linux.action.TOGGLE_WAKELOCK"
        private const val EXTRA_VM_NAME = "vm_name"

        fun start(context: Context, vmName: String) {
            val intent = Intent(context, VmForegroundService::class.java).apply {
                action = ACTION_START
                putExtra(EXTRA_VM_NAME, vmName)
            }
            context.startForegroundService(intent)
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, VmForegroundService::class.java))
        }
    }

    private var wakeLock: PowerManager.WakeLock? = null
    private var wakeLockEnabled = true
    private var currentVmName = "ARM64 Linux VM"

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        ensureChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> {
                releaseWakeLock()
                AvfBackendBridge.stop()
                runCatching { TerAppNative.nativeStopAllVms() }
                runCatching { TerAppNative.nativeDisconnectAllRemoteSessions() }
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_TOGGLE_WAKELOCK -> {
                wakeLockEnabled = !wakeLockEnabled
                if (wakeLockEnabled) {
                    acquireWakeLock()
                } else {
                    releaseWakeLock()
                }
                val mgr = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
                mgr.notify(NOTIF_ID, buildNotification(currentVmName))
                return START_STICKY
            }
        }

        currentVmName = intent?.getStringExtra(EXTRA_VM_NAME) ?: "ARM64 Linux VM"
        val notification = buildNotification(currentVmName)
        val started = runCatching {
            if (Build.VERSION.SDK_INT >= 34) {
                startForeground(NOTIF_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
            } else {
                startForeground(NOTIF_ID, notification)
            }
        }.onFailure { err ->
            android.util.Log.w("Cinux", "startForeground failed: ${err.message}")
            stopSelf()
        }.isSuccess
        if (!started) {
            return START_NOT_STICKY
        }

        if (wakeLockEnabled) {
            acquireWakeLock()
        } else {
            releaseWakeLock()
        }
        return START_STICKY
    }

    override fun onDestroy() {
        releaseWakeLock()
        super.onDestroy()
    }

    private fun acquireWakeLock() {
        if (wakeLock?.isHeld == true) return
        runCatching {
            val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
            val lock = wakeLock ?: pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Cinux::VmWakeLock").apply {
                setReferenceCounted(false)
            }.also { wakeLock = it }
            lock.acquire(10 * 60 * 60 * 1000L)
        }.onFailure { err ->
            android.util.Log.w("Cinux", "wakeLock acquire failed: ${err.message}")
        }
    }

    private fun releaseWakeLock() {
        wakeLock?.let { if (it.isHeld) runCatching { it.release() } }
        wakeLock = null
    }

    private fun ensureChannel() {
        val mgr = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Cinux Linux VM",
            NotificationManager.IMPORTANCE_LOW
        ).apply {
            description = "Menjaga sesi VM Linux ARM64 tetap aktif di latar belakang."
        }
        mgr.createNotificationChannel(channel)
    }

    private fun buildNotification(vmName: String): Notification {
        val openIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val stopIntent = PendingIntent.getService(
            this,
            1,
            Intent(this, VmForegroundService::class.java).apply { action = ACTION_STOP },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val toggleWakeIntent = PendingIntent.getService(
            this,
            2,
            Intent(this, VmForegroundService::class.java).apply { action = ACTION_TOGGLE_WAKELOCK },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val statusText = if (wakeLockEnabled) {
            "Sesi VM / SSH aktif · WakeLock ON"
        } else {
            "Sesi VM / SSH aktif · Hemat daya"
        }
        val toggleLabel = if (wakeLockEnabled) "Lepas WakeLock" else "Tahan CPU"
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setContentTitle("Cinux · $vmName")
            .setContentText(statusText)
            .setOngoing(true)
            .setContentIntent(openIntent)
            .addAction(0, toggleLabel, toggleWakeIntent)
            .addAction(0, "Stop", stopIntent)
            .build()
    }
}
