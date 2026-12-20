package io.github.zidan44.mailcraft

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import io.github.zidan44.mailcraft.ui.Screens

class MainActivity : ComponentActivity() {
    private val zoneChanged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = mail.timeZoneChanged()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        registerReceiver(zoneChanged, IntentFilter(Intent.ACTION_TIMEZONE_CHANGED))
        setContent {
            Theme {
                // Back is the screens' own (a screen, then the inbox, then out of the app).
                Screens(mail)
            }
        }
    }

    // Android may end the app's process once it's out of sight, unannounced: its data files are
    // sealed now, as the desktop seals them as it closes.
    override fun onStop() {
        super.onStop()
        Core.background()
    }

    override fun onDestroy() {
        unregisterReceiver(zoneChanged)
        super.onDestroy()
    }

    private val mail: Mail get() = App.mail(this)
}

/** One core per process: the activity is made again on rotation, the core is not. */
object App {
    private var instance: Mail? = null
    fun mail(context: Context): Mail = instance ?: Mail(context.applicationContext).also { instance = it }
}

/** MailCraft's own colour, as the desktop's theme has it (`ui-egui/src/look/theme.rs`). */
private val AppColor = Color(0xFF0E7C86)
private val AppColorDark = Color(0xFF3FB8C4)

@Composable
private fun Theme(content: @Composable () -> Unit) {
    val colors = if (isSystemInDarkTheme()) darkColorScheme(primary = AppColorDark, onPrimary = Color(0xFF0B1E21)) else lightColorScheme(primary = AppColor)
    // A Surface under every screen: those without a Scaffold of their own (the welcome, the
    // assistant's chats) would otherwise show the window's dark background under the light
    // scheme's dark text.
    MaterialTheme(colorScheme = colors) {
        Surface(Modifier.fillMaxSize(), color = colors.background, content = content)
    }
}
