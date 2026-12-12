# libmurka.so registers its natives on this class by name (JNI_OnLoad -> RegisterNatives),
# so neither the class nor its native methods may be renamed or removed by R8.
-keep class com.kbs.murkaengine.player.core.NativeBridge {
    native <methods>;
}
