package hypersweep_native;

// The Rust side of these is in src/plat.rs. The package name is fixed so that
// the native names do not change with the app id.
public class Native {
    public native static void init(Object activity, String filesDir, float density);
    public native static void metrics(float density, int left, int top, int right, int bottom);
    public native static void foreground(boolean on);
    // One finger of a touch event. kind: 0 down, 1 moved, 2 up, 3 all taken away.
    public native static void touch(int kind, int id, float x, float y);
    // The touch event is whole: hand it to the game.
    public native static void touchEnd();
}
