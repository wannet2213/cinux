# Keep JNI entry points invoked by libterapp_core.so
-keep class com.cinux.linux.bridge.TerAppNative { *; }
-keep class com.cinux.linux.bridge.TerminalSnapshot { *; }
-keep class com.cinux.linux.bridge.AvfBackendBridge { *; }
-dontwarn android.system.virtualmachine.**
