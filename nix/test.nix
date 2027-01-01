# Starts Android in a virtual machine with a desktop, using the NixOS module. Apps open there too, but the
# virtual machine has no GPU, so their pictures can't be tested.
{
  lib,
  testers,
  fetchurl,
  runCommand,
  unzip,
  module,
  testApps,
  oldBridge,
}:
let
  # The images "waydroid init" would download.
  android =
    let
      mirror = "https://downloads.sourceforge.net/project/waydroid/images";
      system = fetchurl {
        url = "${mirror}/system/lineage/waydroid_x86_64/lineage-20.0-20260927-VANILLA-waydroid_x86_64-system.zip";
        hash = "sha256-BTVSclv0riXi0/fm8ZRyAylKqdc9wX/h86vmRuXTvYo=";
      };
      vendor = fetchurl {
        url = "${mirror}/vendor/waydroid_x86_64/lineage-20.0-20261022-MAINLINE-waydroid_x86_64-vendor.zip";
        hash = "sha256-kWY8M3ATFFIItsUz1+H6KpFamGTdyPxWlm9AzXWWSKw=";
      };
    in
    runCommand "waydroid-images" { nativeBuildInputs = [ unzip ]; } ''
      mkdir $out
      unzip ${system} -d $out & unzip ${vendor} -d $out
      wait
    '';
in
testers.runNixOSTest {
  name = "apklander";
  node.pkgsReadOnly = false; # To allow the ARM translator, which is not free software.

  nodes.machine =
    { lib, pkgs, ... }:
    {
      imports = [ module ];
      nixpkgs.config.allowUnfreePredicate = package: lib.getName package == "libndk-translation";

      programs.apklander = {
        enable = true;
        settings = {
          appearance.dark_mode = "on";
          devices.camera = false;
          apps."com.android.calculator2".internet = false;
        };
      };
      # Waydroid uses these instead of downloading any.
      environment.etc."waydroid-extra/images".source = android;
      environment.etc."test-apps".source = testApps;
      environment.systemPackages = [
        pkgs.glib
        pkgs.mako
        pkgs.playerctl
      ];
      # Shows notifications.
      services.dbus.packages = [ pkgs.mako ];
      systemd.packages = [ pkgs.mako ];
      # A real download takes longer than logging in.
      systemd.services.apklander-download.preStart = "until [ -e /run/download-android ]; do sleep 0.2; done";

      # For hibernation.
      zramSwap.enable = true;

      users.users.alice.isNormalUser = true;
      services.getty.autologinUser = "alice";
      programs.sway.enable = true;
      programs.bash.loginShellInit = ''
        [ "$(tty)" != /dev/tty1 ] || exec sway
      '';
      # Drawn by the CPU, but can share buffers, which the daemon needs.
      environment.variables = {
        WLR_BACKENDS = "headless";
        WLR_LIBINPUT_NO_DEVICES = "1";
        WLR_RENDERER = "gles2";
        WLR_RENDERER_ALLOW_SOFTWARE = "1";
      };

      virtualisation = {
        cores = 6;
        memorySize = 6144;
        diskSize = 8192;
        qemu.options = [ "-vga none -device virtio-gpu-pci" ];
      };

      specialisation = {
        manual.configuration.programs.apklander = {
          autoStart = lib.mkForce false;
          armTranslator = null;
          settings = lib.mkForce { devices.microphone = false; };
        };
        off.configuration = {
          programs.apklander.enable = lib.mkForce false;
          virtualisation.waydroid.enable = true;
        };
      };
    };

  testScript = ''
    import json
    import re
    import time

    RUNTIME = "/run/user/$(id -u)"
    USER = f"XDG_RUNTIME_DIR={RUNTIME} DBUS_SESSION_BUS_ADDRESS=unix:path={RUNTIME}/bus"
    ANDROID = "waydroid shell --"
    OVERLAY = "/var/lib/waydroid/overlay/system"
    VIDEO = "/var/lib/waydroid/overlay/vendor/etc/media_codecs_shaping.xml"
    GROUP = "/sys/fs/cgroup/lxc.payload.waydroid"
    CORES = f"{GROUP}/cpuset.cpus"
    TEST_APP = "io.github.drazere.apklander.test"


    def alice(command):
        return f"su alice -c '{USER} {command}'"


    def is_running():
        machine.wait_until_succeeds(alice("apklander status") + " | grep -x 'Android is running'", timeout=300)


    def ask_daemon(method):
        call = "busctl --user -j call io.github.drazere.APKLander /io/github/drazere/APKLander io.github.drazere.APKLander"
        return json.loads(machine.succeed(alice(f"{call} {method}")))["data"][0]


    def fixed_settings():
        return sorted(ask_daemon("Fixed"))


    machine.wait_until_succeeds(alice("systemctl --user is-active graphical-session.target"), timeout=120)
    # Waydroid would show notifications by itself if this is there before Android.
    machine.wait_until_succeeds(alice("makoctl list"), timeout=30)

    with subtest("Android starts by itself after its download"):
        machine.wait_until_succeeds(alice("apklander status") + " | grep -x 'Android is downloading'", timeout=60)
        machine.succeed("touch /run/download-android")
        machine.wait_until_succeeds("grep libndk_translation /var/lib/waydroid/waydroid_base.prop", timeout=120)
        machine.succeed(f"test -e {OVERLAY}/etc/init/apklander.rc")
        # The virtual GPU has no 3D support, which Waydroid doesn't notice by itself.
        machine.succeed(
            "sed -i '/^.properties.$/a ro.hardware.gralloc = default\\nro.hardware.egl = swiftshader' /var/lib/waydroid/waydroid.cfg",
            "waydroid upgrade --offline",
        )
        is_running()

    with subtest("A missing connection to the internet is shown"):
        # This machine has none.
        machine.wait_until_succeeds(
            alice("apklander status") + " | grep -x 'Apps have no internet. Android is only connected to this computer'",
            timeout=60,
        )

    with subtest("The usual reasons for problems are found"):
        # It fails, because this machine has no internet.
        status, report = machine.execute(alice("apklander doctor"))
        print(report)
        assert status == 1, status
        for line in [
            r"ok +Sound ", r"ok +Linux +The kernel has binder", r"ok +Waydroid +Version 1", r"ok +Android +It's running",
            r"ok +ARM apps +They run through libndk_translation", r"ok +Disk ", r"PROBLEM +Internet +Apps have no internet",
            r"ok +Settings ",
        ]:
            assert re.search(f"^{line}", report, re.M), line

    with subtest("Images of the computer's own aren't replaced"):
        assert machine.succeed(alice("apklander waydroid")) == "Android comes from the original Waydroid\n"
        assert "can't be replaced" in machine.fail(alice("apklander waydroid apklander") + " 2>&1")

    with subtest("Android uses the better rule for little memory"):
        machine.succeed(f"{ANDROID} getprop ro.lmk.use_minfree_levels | grep -x false")

    with subtest("Fixed settings reach Android and can't be changed"):
        assert fixed_settings() == [
            "appearance.dark_mode", "apps.com.android.calculator2.internet", "devices.camera"
        ], fixed_settings()
        machine.fail(alice("apklander config devices.camera on"))
        machine.succeed(alice("apklander config devices.location off"))
        machine.wait_until_succeeds(f"{ANDROID} cmd uimode night | grep yes", timeout=30)
        machine.wait_until_succeeds(f"{ANDROID} cmd location is-location-enabled | grep false", timeout=30)

    with subtest("The number of cores can be limited"):
        machine.succeed(alice("apklander config performance.cores 2"))
        machine.wait_until_succeeds(f"test $(cat {CORES}) = 0-1", timeout=30)
        machine.wait_until_succeeds(f"test $({ANDROID} grep -c processor /system/etc/cpuinfo.arm64.txt) = 2", timeout=30)
        machine.succeed(alice("apklander config performance.cores all"))
        machine.wait_until_succeeds(f"test $(cat {CORES}) = 0-5", timeout=30)
        machine.wait_until_succeeds(f"test $({ANDROID} grep -c processor /system/etc/cpuinfo.arm64.txt) = 6", timeout=30)

    with subtest("Android's apps are in the menu"):
        entries = "~alice/.local/share/applications/io.github.drazere.APKLander.app"
        machine.succeed(f"grep -x 'Exec=apklander run --notify com.android.calculator2' {entries}.com.android.calculator2.desktop")

    with subtest("Android uses the keyboard that knows other layouts"):
        keyboard = "io.github.drazere.apklander.keyboard/.Keyboard"
        machine.wait_until_succeeds(f"{ANDROID} settings get secure default_input_method | grep -x {keyboard}", timeout=30)

    with subtest("Only APKLander shares the clipboard"):
        # Without the empty input, these would read what the test wants to run next.
        services = machine.succeed(f"{ANDROID} service list </dev/null")
        assert "clipboard:" in services and "waydroidclipboard" not in services, services
        drivers = machine.succeed(f"{ANDROID} lshal </dev/null 2>/dev/null")
        assert "IWaydroidDisplay" in drivers and "IWaydroidClipboard" not in drivers, drivers

    def install(file):
        return machine.succeed(alice(f"apklander install {file}")).strip()


    def refuses(file, reason):
        output = machine.fail(alice(f"apklander install {file}") + " 2>&1")
        assert reason in output, output


    def runs(app, expected):
        # Without a GPU, APKLander closes the window at once. So this starts it in Android itself.
        machine.succeed(f"{ANDROID} am start -W -n {TEST_APP}.{app}/{TEST_APP}.Main")
        machine.wait_until_succeeds(f"{ANDROID} logcat -d -s apklander-test | grep '{TEST_APP}.{app}: {expected}'", timeout=30)


    with subtest("Apps can be installed and updated, also for ARM"):
        assert install("/etc/test-apps/arm.apk") == "Installed ARM test 1.0"
        assert install("/etc/test-apps/arm-update.apk") == "Installed ARM test 2.0"
        install("/etc/test-apps/arm32.apk")
        runs("arm", "native code for arm64")
        runs("arm32", "native code for arm,")
        machine.wait_until_succeeds(f"grep NoDisplay=false {entries}.{TEST_APP}.arm.desktop", timeout=30)

    with subtest("Waydroid's own entries for apps are hidden"):
        for package in [f"{TEST_APP}.arm", "com.android.calculator2"]:
            entry = f"~alice/.local/share/applications/waydroid.{package}.desktop"
            # Both Waydroid and APKLander have changed this file.
            machine.wait_until_succeeds(f"grep 'Exec=waydroid app launch' {entry}", timeout=30)
            machine.succeed(f"grep -x NoDisplay=true {entry}")

    with subtest("Apps in several parts can be installed"):
        # Android's users can't read this one, so it has to be copied.
        machine.succeed("install -m 600 -o alice /etc/test-apps/parts.xapk /tmp/private.xapk")
        install("/tmp/private.xapk")
        install("/etc/test-apps/parts.apks")
        runs("xapk", "native code for arm64, expansion: expansion works")
        runs("apks", "native code for x86")

    with subtest("The kind of processor that apps are made for is known"):
        machine.wait_until_succeeds(f"grep NoDisplay=false {entries}.{TEST_APP}.apks.desktop", timeout=30)
        abis = {app["package"]["data"].removeprefix(f"{TEST_APP}."): app["abi"]["data"] for app in ask_daemon("Apps")}
        found = {name: abis[name] for name in ["arm", "arm32", "xapk", "apks"]}
        expected = {"arm": "arm64-v8a", "arm32": "armeabi-v7a", "xapk": "arm64-v8a", "apks": "x86_64"}
        assert found == expected, found

    chat = f"{TEST_APP}.apks"


    def message(title):
        machine.succeed(f"{ANDROID} am broadcast -n {chat}/{TEST_APP}.Chat --es title {title} --es text 'Hi & <b>bye</b>'")


    def notifications():
        return machine.succeed(alice("makoctl list"))


    def happens(what, text):
        machine.wait_until_succeeds(f"{ANDROID} logcat -d -s {what} | grep '{text}'", timeout=30)


    with subtest("Notifications arrive on the desktop, and clicks in the app"):
        machine.succeed(f"{ANDROID} pm grant {chat} android.permission.POST_NOTIFICATIONS")
        assert "waydroidnotifications" not in machine.succeed(f"{ANDROID} service list </dev/null")
        message("Ada")
        machine.wait_until_succeeds(alice("makoctl list") + " | grep Ada", timeout=30)
        shown = notifications()
        assert shown.count("Notification ") == 1 and "App name: More parts test" in shown, shown
        assert "Hi &amp; &lt;b&gt;bye" in machine.succeed(alice("makoctl list -j"))
        machine.succeed(alice("makoctl invoke 2"))
        happens("apklander-test", "read Ada")
        machine.wait_until_fails(alice("makoctl list") + " | grep Ada", timeout=30)

        message("Bob")
        machine.wait_until_succeeds(alice("makoctl list") + " | grep Bob", timeout=30)
        in_android = f"{ANDROID} dumpsys notification --noredact | grep 'NotificationRecord.*pkg={chat}'"
        machine.succeed(in_android, alice("makoctl dismiss"))
        machine.wait_until_fails(in_android, timeout=30)

        # The window closes at once without a GPU, but the right screen still opens in it.
        message("Cy")
        machine.wait_until_succeeds(alice("makoctl list") + " | grep Cy", timeout=30)
        machine.succeed(alice("makoctl invoke"))
        happens("ActivityTaskManager", "START u0 {act=Cy .*test.Main")
        machine.fail(f"{ANDROID} logcat -d -s ActivityTaskManager | grep 'Abort background activity'")

    with subtest("Notifications can be turned off for one app"):
        machine.succeed(alice(f"apklander config apps.{chat}.notifications off"))
        time.sleep(2)
        message("Di")
        time.sleep(2)
        assert "Di" not in notifications(), notifications()
        machine.fail(in_android)
        machine.succeed(alice(f"apklander config apps.{chat}.notifications on"))

    with subtest("The desktop controls what apps play"):
        def player(command, expected, timeout=30):
            wanted = f"grep -x '{expected}'"
            machine.wait_until_succeeds(alice(f"playerctl -p apklander.{chat} {command}") + f" | {wanted}", timeout=timeout)

        machine.fail(alice("playerctl status"))
        machine.succeed(f"{ANDROID} am start-foreground-service -n {chat}/{TEST_APP}.Player")
        player("status", "Playing")
        player("metadata title", "First")
        player("metadata artist", "Ada & Bob")
        cover = machine.succeed(alice("playerctl metadata mpris:artUrl")).strip().removeprefix("file://")
        machine.succeed(f"head -c 3 {cover} | od -An -tx1 | grep 'ff d8 ff'")

        machine.succeed(alice("playerctl position 300"))
        player("position", "30[0-9][.].*")
        machine.succeed(alice("playerctl play-pause"))
        player("status", "Paused")
        machine.succeed(alice("playerctl next"))
        player("metadata title", "Second")
        player("status", "Playing")
        machine.fail(f"test -e {cover}")

    asleep = f"grep -x 'frozen 1' {GROUP}/cgroup.events"
    awake = f"grep -x 'frozen 0' {GROUP}/cgroup.events"
    with subtest("Android stays awake while something plays"):
        machine.succeed(alice("apklander config hibernation.sleep_after 0"))
        time.sleep(15)
        machine.succeed(awake)
        assert "while an app plays something" in machine.fail(alice("apklander sleep") + " 2>&1")
        machine.succeed(alice("playerctl pause"))
        machine.wait_until_succeeds(asleep, timeout=30)
        machine.succeed(alice("playerctl play"))
        player("status", "Playing")
        time.sleep(10)
        machine.succeed(awake, alice("playerctl stop"))
        machine.wait_until_fails(alice("playerctl status"), timeout=30)
        machine.succeed(alice("apklander config hibernation.sleep_after 1"))

    with subtest("App files open in the settings panel"):
        for file in ["arm.apk", "parts.xapk", "parts.apks"]:
            info = machine.succeed(f"gio info -a standard::content-type /etc/test-apps/{file}")
            file_type = info.split("standard::content-type: ")[1].split()[0]
            assert "io.github.drazere.APKLander.desktop" in machine.succeed(alice(f"gio mime {file_type}")).splitlines()[0]

    with subtest("Files that can't be installed are explained"):
        refuses("/etc/test-apps/arm.apk", "A newer version of this app is already installed")
        refuses("/etc/test-apps/arm-foreign.apk", "already installed from another source")
        refuses("/etc/test-apps/needs-newer.apk", "This app needs Android 16, and this is Android 13")
        refuses("/etc/test-apps/only-part.apk", "only one part of an app")
        refuses("/etc/test-apps/not-an-app.apk", "This isn't an Android app")
        refuses("/etc", "it isn't a file")
        # Nothing may be left of the files that were unpacked.
        files = machine.succeed(f"{ANDROID} ls /data/local/tmp").split()
        assert "apklander" in files and "apklander-install" not in files, files

    with subtest("App stores say why they can't be downloaded"):
        # This virtual machine has no internet.
        for name, host in [("aurora-store", "f-droid.org"), ("microg", "microg.org")]:
            output = machine.fail(alice(f"apklander add {name}") + " 2>&1")
            assert f"Can't reach {host}. Check the internet connection" in output, output
            machine.succeed(alice(f"apklander remove {name}"))
        assert "there is no" in machine.fail(alice("apklander add something") + " 2>&1")
        # Google Play would replace Android, which isn't possible with images that came with the computer.
        output = machine.fail(alice("apklander add google-play") + " 2>&1")
        assert "Android comes from /etc/waydroid-extra/images" in output, output
        machine.succeed(alice("apklander remove google-play"), alice("apklander status") + " | grep running")
        assert "isn't running with Google Play" in machine.fail(alice("apklander google-id") + " 2>&1")

    with subtest("The apps that came with Android can be in the menu"):
        calculator = f"{entries}.com.android.calculator2.desktop"
        machine.succeed(f"grep NoDisplay=true {calculator}")
        machine.succeed(alice("apklander config appearance.system_apps on"))
        machine.wait_until_succeeds(f"grep NoDisplay=false {calculator}", timeout=10)

    with subtest("The memory of apps is shown, and they can be ended"):
        start = f"{ANDROID} am broadcast --include-stopped-packages -n {chat}/{TEST_APP}.Chat --es title Hi --es text Hi"
        machine.succeed(start)
        # Waydroid's shell always succeeds, whatever the command says.
        running = f"{ANDROID} pidof {chat} | grep ."
        machine.wait_until_succeeds(running, timeout=30)
        machine.wait_until_succeeds(alice("apklander memory") + f" | grep -E '^ +[0-9]+ MB .*{chat}'", timeout=10)
        machine.succeed(alice(f"apklander kill {chat}"))
        machine.wait_until_fails(running, timeout=5)
        machine.succeed("sleep 2")
        machine.fail(running)
        assert "is needed by Android" in machine.fail(alice("apklander kill com.android.systemui") + " 2>&1")
        machine.succeed(start)
        machine.wait_until_succeeds(running, timeout=30)
        machine.succeed(alice("apklander kill --unused"))
        machine.wait_until_fails(running, timeout=5)
        machine.succeed("sleep 2")
        machine.fail(running)

    with subtest("Memory that Android doesn't use can be taken back"):
        def reclaim(what):
            machine.succeed(f"systemctl start apklander-shrink@{what}.service")

        def number(name):
            return int(machine.succeed(f"awk '$1 == \"{name}\" {{ print $2 }}' {GROUP}/memory.stat"))

        machine.succeed(f"{ANDROID} sh -c 'cat /system/framework/*.jar /system/app/*/*.apk /system/priv-app/*/*.apk >/dev/null'")
        before = number("file")
        reclaim("files")
        assert number("file") < before - 30_000_000, (before, number("file"))
        machine.succeed(start)
        machine.wait_until_succeeds(running, timeout=30)
        user = machine.succeed(f"stat -c %u /proc/$(pgrep -f '^{chat}')").strip()
        reclaim(user)
        machine.wait_until_succeeds(f"test $(awk '/^VmSwap/ {{ print $2 }}' /proc/$(pgrep -f '^{chat}')/status) -gt 1000", timeout=5)
        machine.succeed(running, alice(f"apklander kill {chat}"))
        # Not apps, but parts of Android.
        machine.fail("systemctl start apklander-shrink@1000.service")
        machine.fail(alice("apklander config performance.save_memory all"))
        # The daemon may do this without a password.
        machine.succeed(alice("systemd-run --user --wait systemctl start --no-ask-password apklander-shrink@files.service"))
        machine.fail(alice("systemd-run --user --wait systemctl start --no-ask-password apklander-shrink@1000.service"))

    with subtest("Apps can be turned off, also Android's own"):
        off = f"{ANDROID} pm list packages -d"
        clock = "com.android.deskclock"
        groups = {app["package"]["data"]: app["group"]["data"] for app in ask_daemon("Packages")}
        assert groups["com.android.egg"] == "unneeded" and groups[clock] == "optional", groups
        assert groups[chat] == "other" and "com.android.systemui" not in groups, groups
        machine.succeed(alice(f"apklander config apps.{clock}.enabled off"))
        machine.wait_until_succeeds(f"{off} | grep -x package:{clock}", timeout=30)
        assert "is turned off" in machine.fail(alice(f"apklander run {clock}") + " 2>&1")
        machine.succeed(alice(f"apklander config apps.{clock}.enabled on"))
        machine.wait_until_fails(f"{off} | grep -x package:{clock}", timeout=30)
        # Written by hand, but Android wouldn't work without it.
        machine.succeed(alice("apklander config apps.com.android.systemui.enabled off"), "sleep 3")
        machine.fail(f"{off} | grep -x package:com.android.systemui")
        # Has to last, even if Android stops right after it. Checked below.
        machine.succeed(alice("apklander config apps.com.android.egg.enabled off"))
        machine.wait_until_succeeds(f"{off} | grep -x package:com.android.egg", timeout=30)

    with subtest("Android can stay awake while no app is open"):
        machine.succeed(alice("apklander config hibernation.sleep_after never"))
        time.sleep(10)
        machine.succeed(awake)

    with subtest("Android sleeps on battery power"):
        # A battery that only exists for tests.
        machine.succeed("modprobe test_power battery_status=discharging ac_online=on")
        machine.succeed(alice("apklander config hibernation.sleep_on_battery on"))
        time.sleep(10)
        machine.succeed(awake, "echo off >/sys/module/test_power/parameters/ac_online")
        machine.wait_until_succeeds(asleep, timeout=60)
        machine.succeed("echo on >/sys/module/test_power/parameters/ac_online")
        machine.wait_until_succeeds(awake, timeout=60)

    with subtest("Android can sleep right away"):
        machine.succeed(alice("apklander sleep"), asleep)
        machine.succeed(alice("apklander config hibernation.sleep_after 0"))
        time.sleep(1)
        machine.wait_until_succeeds(asleep, timeout=20)

    with subtest("Android hibernates while no app is open"):
        machine.succeed(alice("apklander config hibernation.stop_after 2"), alice("apklander config hibernation.after 1"))
        machine.fail(alice("apklander config hibernation.after 0.5"))
        machine.wait_until_succeeds(f"test $(cat {GROUP}/memory.swap.current) -gt 100000000", timeout=240)
        machine.succeed(asleep)
        machine.succeed(alice("apklander status") + " | grep -x 'Android is running'")
        machine.wait_until_succeeds(alice("apklander status") + " | grep -x 'Android is stopped'", timeout=120)
        machine.succeed(alice("apklander config hibernation.stop_after never"))
        machine.succeed(alice("apklander run com.android.calculator2"), timeout=300)

    with subtest("Android can stop, and opening an app starts it again"):
        machine.succeed(alice("apklander config performance.cores 3"))
        machine.fail(alice("apklander config performance.video 4320p"))
        machine.succeed(alice("apklander config performance.video 2160p"))
        machine.wait_until_succeeds(f"grep 4096x3072 {VIDEO}", timeout=30)
        machine.succeed(alice("apklander stop"))
        machine.wait_until_succeeds(alice("apklander status") + " | grep -x 'Android is stopped'", timeout=60)
        assert "Android isn't running" in machine.fail(alice("apklander hibernate") + " 2>&1")
        assert "already downloaded" in machine.fail(alice("apklander download") + " 2>&1")
        machine.succeed(alice("apklander stop"))
        # So does installing one. And if Waydroid's files are there without APKLander's, they are added.
        machine.succeed(f"rm {OVERLAY}/etc/init/apklander.rc")
        machine.succeed(alice("apklander install /etc/test-apps/arm-update.apk"), timeout=300)
        machine.succeed(f"test -e {OVERLAY}/etc/init/apklander.rc")
        machine.succeed(alice("apklander run com.android.calculator2"), timeout=300)
        # Software graphics can't share pictures, and the user is told so.
        machine.wait_until_succeeds("journalctl _UID=$(id -u alice) | grep \"Android can't use this computer's GPU\"", timeout=60)
        machine.succeed(f"test $(cat {CORES}) = 0-2")
        machine.succeed(f"{ANDROID} pm list packages -d | grep -x package:com.android.egg")
        machine.succeed(f"{ANDROID} dumpsys media.player | grep -A40 OMX.google.vp9.decoder | grep 2x2-4096x3072")
        machine.succeed(alice("apklander config performance.video 1080p"))
        machine.wait_until_fails(f"test -e {VIDEO}", timeout=30)
        machine.succeed(alice("apklander config performance.cores all"))

    with subtest("Updating the package doesn't restart Android"):
        config, applied = "/var/lib/waydroid/waydroid.cfg", "/var/lib/waydroid/waydroid_base.prop"
        system = machine.succeed("pgrep -x system_server")
        # As if it came from a version that didn't have this line.
        machine.succeed(f"sed -i /use_minfree_levels/d {config} {applied}", "apklander-setup update")
        machine.succeed(f"grep -x 'ro.lmk.use_minfree_levels = false' {config}")
        machine.fail(f"grep use_minfree_levels {applied}")
        assert machine.succeed("pgrep -x system_server") == system

    with subtest("After an update, an old bridge is explained"):
        # This is what an update looks like to the daemon until Android restarts.
        bridge = f"{OVERLAY}/framework/apklander-bridge.jar"
        # The daemon must not bring Waydroid's service back while that is being replaced.
        machine.succeed("systemctl stop waydroid-container", "sleep 3")
        machine.fail("systemctl is-active waydroid-container")
        machine.succeed("systemctl start waydroid-container", "cp ${oldBridge}/bridge.jar " + bridge)
        machine.succeed(f"grep -x ro.lmk.use_minfree_levels=false {applied}")
        machine.wait_until_succeeds(alice("apklander status") + " | grep -x 'Android is stopped'", timeout=60)
        # Whoever is waiting for something has to hear about it.
        output = machine.fail(alice("timeout 100 apklander add microg") + " 2>&1")
        assert "Restart the computer to finish the update" in output, output
        machine.succeed("systemctl restart waydroid-container")
        output = machine.fail(alice("timeout 100 apklander add microg") + " 2>&1")
        assert "Can't reach microg.org" in output, output

    with subtest("Without autostart, Android starts when it's needed, and without a translator"):
        machine.succeed("/run/booted-system/specialisation/manual/bin/switch-to-configuration test >&2")
        machine.fail(f"test -e {OVERLAY}/lib64/libndk_translation.so")
        machine.succeed(alice("systemctl --user stop apklander"))
        assert "stopped" in machine.succeed(alice("apklander status"))
        assert fixed_settings() == ["devices.microphone"], fixed_settings()
        is_running()
        assert "arm64-v8a" not in machine.succeed(f"{ANDROID} getprop ro.product.cpu.abilist")
        refuses("/etc/test-apps/arm.apk", "the ARM translator isn't installed")
        machine.succeed("grep swiftshader /var/lib/waydroid/waydroid.cfg")

    with subtest("Turning it off removes it from Android"):
        machine.succeed("/run/booted-system/specialisation/off/bin/switch-to-configuration test >&2")
        machine.fail(f"test -e {OVERLAY}/etc/init/apklander.rc")
        machine.fail("test -e /var/lib/waydroid/overlay/vendor/etc")
        machine.fail("test -e /var/lib/waydroid/apklander-files")
        machine.succeed(f"test -e {config}")
        machine.fail(f"grep use_minfree_levels {config} {applied}")
  '';
}
