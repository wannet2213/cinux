package com.terapp.linux

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import com.terapp.linux.ui.screens.TerAppRoot
import com.terapp.linux.ui.theme.TerAppTheme

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val autostartVmId = intent?.getStringExtra("autostart_vm")
        setContent {
            TerAppTheme {
                TerAppRoot(autostartVmId = autostartVmId)
            }
        }
    }
}
