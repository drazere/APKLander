// SPDX-License-Identifier: GPL-3.0-or-later
import android.content.AttributionSource;
import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.PixelFormat;
import android.hardware.HardwareBuffer;
import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.media.Image;
import android.media.ImageReader;
import android.os.Handler;
import android.os.Looper;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.util.HashMap;
import java.util.Map;

/** Usage: Probe SOCKET COMPONENT WIDTH HEIGHT DPI */
public final class Probe {
    private static final int BUFFERS = 4;

    // DisplayManager's hidden VIRTUAL_DISPLAY_FLAG_* values.
    private static final int SUPPORTS_TOUCH = 1 << 6;
    private static final int DESTROY_CONTENT_ON_REMOVAL = 1 << 8;
    private static final int TRUSTED = 1 << 10;
    private static final int OWN_DISPLAY_GROUP = 1 << 11;
    private static final int ALWAYS_UNLOCKED = 1 << 12;

    static native int accept(String path);
    static native long bufferId(HardwareBuffer buffer);
    static native int send(int fd, HardwareBuffer buffer);
    /** The ID of a buffer the host is done with, or -1 once it disconnects. */
    static native long receiveReleased(int fd);

    /** The system only accepts displays from a package that belongs to our user, which is "shell". */
    private static final class ShellContext extends ContextWrapper {
        ShellContext(Context base) { super(base); }
        @Override public String getPackageName() { return "com.android.shell"; }
        @Override public String getOpPackageName() { return "com.android.shell"; }
        @Override public Context getApplicationContext() { return this; }
        @Override public AttributionSource getAttributionSource() {
            return new AttributionSource.Builder(2000).setPackageName("com.android.shell").build();
        }
    }

    private static Context systemContext() throws Exception {
        Class<?> cls = Class.forName("android.app.ActivityThread");
        Constructor<?> constructor = cls.getDeclaredConstructor();
        constructor.setAccessible(true);
        Object thread = constructor.newInstance();
        Field current = cls.getDeclaredField("sCurrentActivityThread");
        current.setAccessible(true);
        current.set(null, thread);
        Field system = cls.getDeclaredField("mSystemThread");
        system.setAccessible(true);
        system.setBoolean(thread, true);
        return (Context) cls.getDeclaredMethod("getSystemContext").invoke(thread);
    }

    public static void main(String[] args) throws Exception {
        System.load("/data/local/tmp/libprobe.so");
        int width = Integer.parseInt(args[2]);
        int height = Integer.parseInt(args[3]);
        int dpi = Integer.parseInt(args[4]);

        Looper.prepareMainLooper();
        Context context = new ShellContext(systemContext());
        Constructor<DisplayManager> constructor = DisplayManager.class.getDeclaredConstructor(Context.class);
        constructor.setAccessible(true);
        DisplayManager displays = constructor.newInstance(context);

        System.out.println("waiting for host");
        int fd = accept(args[0]);
        if (fd < 0) throw new IllegalStateException("accept failed: " + fd);

        ImageReader reader = ImageReader.newInstance(width, height, PixelFormat.RGBA_8888, BUFFERS,
                HardwareBuffer.USAGE_GPU_SAMPLED_IMAGE | HardwareBuffer.USAGE_GPU_COLOR_OUTPUT);
        Map<Long, Image> onHost = new HashMap<>();

        reader.setOnImageAvailableListener(r -> {
            synchronized (onHost) {
                if (onHost.size() >= BUFFERS - 1) return; // Picked up when the host releases one.
                sendLatest(r, fd, onHost);
            }
        }, new Handler(Looper.getMainLooper()));

        Thread releases = new Thread(() -> {
            long id;
            while ((id = receiveReleased(fd)) != -1) {
                synchronized (onHost) {
                    Image image = onHost.remove(id);
                    if (image != null) image.close();
                    sendLatest(reader, fd, onHost);
                }
            }
            System.out.println("host disconnected");
            System.exit(0);
        });
        releases.start();

        VirtualDisplay display = displays.createVirtualDisplay("apklander-probe", width, height, dpi,
                reader.getSurface(),
                DisplayManager.VIRTUAL_DISPLAY_FLAG_PUBLIC | DisplayManager.VIRTUAL_DISPLAY_FLAG_OWN_CONTENT_ONLY
                        | SUPPORTS_TOUCH | DESTROY_CONTENT_ON_REMOVAL | TRUSTED | OWN_DISPLAY_GROUP
                        | ALWAYS_UNLOCKED);
        int id = display.getDisplay().getDisplayId();
        System.out.println("display=" + id);
        new ProcessBuilder("am", "start", "--display", Integer.toString(id), "-f", "0x18000000", "-n", args[1])
                .inheritIO().start();
        Looper.loop();
    }

    private static void sendLatest(ImageReader reader, int fd, Map<Long, Image> onHost) {
        Image image = reader.acquireLatestImage();
        if (image == null) return;
        try (HardwareBuffer buffer = image.getHardwareBuffer()) {
            image.getFence().awaitForever();
            long id = bufferId(buffer);
            onHost.put(id, image);
            int error = send(fd, buffer);
            if (error != 0) System.out.println("send failed: " + error);
        } catch (java.io.IOException e) {
            throw new RuntimeException(e);
        }
    }
}
