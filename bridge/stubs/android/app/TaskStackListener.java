package android.app;

/** Compile-time stand-in for a hidden Android class. Never packaged. */
public abstract class TaskStackListener extends ITaskStackListener.Stub {
    public void onTaskRemoved(int taskId) {}
}
