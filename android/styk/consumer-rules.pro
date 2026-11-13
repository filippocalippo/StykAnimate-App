# The native library registers NativeBridge's methods by name and calls these classes by name: an app that shrinks its code
# must keep them as they are.
-keep class com.stykanimate.engine.NativeBridge { *; }
-keep class com.stykanimate.engine.StykException { <init>(java.lang.String); }
-keep class com.stykanimate.engine.StykPanicException { <init>(java.lang.String); }
-keep interface com.stykanimate.engine.StageListener { *; }
