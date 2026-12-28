package android.app;

/** Compile-time stand-in for a hidden Android class. Never packaged. */
public interface ITaskStackListener extends android.os.IInterface {
    abstract class Stub extends android.os.Binder implements ITaskStackListener {
        @Override public android.os.IBinder asBinder() { throw new UnsupportedOperationException(); }
    }
}
