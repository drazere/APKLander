// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

FormCard.FormCardPage {
    id: page

    readonly property bool canSleep: Daemon.settings["hibernation.sleep_after"] !== "never" || Daemon.settings["hibernation.sleep_on_battery"] === true
    readonly property bool isAppOpen: Object.values(Daemon.apps).some(app => app.open)

    title: qsTr("Performance")

    function gigabytes(bytes: real): string {
        return qsTr("%1 GB").arg((bytes / 1024 ** 3).toLocaleString(Qt.locale(), "f", 1));
    }

    actions: [
        Kirigami.Action {
            text: qsTr("Sleep now")
            icon.name: "system-suspend-symbolic"
            tooltip: page.isAppOpen ? qsTr("Close your Android apps first") : qsTr("Pause Android until you open an app")
            enabled: Daemon.android === "running" && !page.isAppOpen && !Daemon.usage.asleep
            onTriggered: Daemon.sleep()
        },
        Kirigami.Action {
            text: qsTr("Hibernate now")
            icon.name: "system-suspend-hibernate-symbolic"
            tooltip: page.isAppOpen ? qsTr("Close your Android apps first") : qsTr("Pause Android and move its memory to swap")
            enabled: Daemon.android === "running" && !page.isAppOpen
            onTriggered: Daemon.hibernate()
        },
        Kirigami.Action {
            text: qsTr("Start Android")
            icon.name: "media-playback-start-symbolic"
            visible: Daemon.android === "stopped"
            onTriggered: Daemon.startAndroid()
        },
        Kirigami.Action {
            text: qsTr("Stop Android")
            icon.name: "system-shutdown-symbolic"
            tooltip: qsTr("Free everything it uses. The next app starts it again")
            visible: Daemon.android !== "stopped"
            enabled: Daemon.android === "running"
            onTriggered: page.isAppOpen ? confirmStop.open() : Daemon.stopAndroid()
        }
    ]

    Confirm {
        id: confirmStop
        title: qsTr("Stop Android?")
        subtitle: qsTr("This closes all open Android apps. What you haven't saved in them may be lost.")
        action: qsTr("Stop Android")
        actionIcon: "system-shutdown-symbolic"
        onConfirmed: Daemon.stopAndroid()
    }

    Timer {
        // Only while someone can see it.
        running: page.isCurrentPage && page.Window.visibility !== Window.Minimized
        interval: 1000
        repeat: true
        triggeredOnStart: true
        onTriggered: Daemon.measure()
    }

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        FormCard.FormTextDelegate {
            text: qsTr("Right now")
            description: {
                const usage = Daemon.usage;
                if (Daemon.android === "starting") {
                    return qsTr("Android is starting");
                }
                if (usage.allowed === undefined) {
                    return qsTr("Android isn't running");
                }
                const allowed = qsTr("Android may use %1 of %2 cores").arg(usage.allowed).arg(Daemon.cores);
                if (usage.asleep) {
                    return qsTr("%1, and is asleep until you open an app").arg(allowed);
                }
                return usage.busy === undefined ? allowed : qsTr("%1, and is using %2").arg(allowed).arg(usage.busy.toLocaleString(Qt.locale(), "f", 1));
            }
        }
        FormCard.FormDelegateSeparator {}
        FormCard.FormTextDelegate {
            id: memory

            visible: Daemon.usage.memory !== undefined
            text: qsTr("Memory")
            description: {
                const { memory = 0, swap = 0 } = Daemon.usage;
                // Less would be shown as 0.0 GB.
                if (swap < 0.05 * 1024 ** 3) {
                    return page.gigabytes(memory);
                }
                const text = Daemon.usage.asleep ? qsTr("%1. Another %2 is in swap until you open an app") : qsTr("%1. Another %2 is still in swap, and only comes back when an app needs it");
                return text.arg(page.gigabytes(memory)).arg(page.gigabytes(swap));
            }
        }
        FormCard.FormDelegateSeparator {
            visible: memory.visible
        }
        SettingChoice {
            text: qsTr("CPU cores")
            key: "performance.cores"
            // One less than there are, because the first choice already means all of them.
            choices: [{ text: qsTr("All (%1)").arg(Daemon.cores), value: "all" }]
                .concat(Array.from({ length: Daemon.cores - 1 }, (_, index) => ({ text: String(index + 1), value: index + 1 })))
        }
    }
    FormCard.FormSectionText {
        text: qsTr("All of Android shares these cores, and a change applies right away, also to apps that are open. Fewer keep the computer cooler and faster for other programs, but games may stutter. Apps that show details about the processor may still list all cores.")
    }
    FormCard.FormHeader {
        title: qsTr("Videos")
    }
    FormCard.FormCard {
        SettingChoice {
            text: qsTr("Highest quality")
            key: "performance.video"
            choices: [
                { text: qsTr("1080p"), value: "1080p" },
                { text: qsTr("1440p"), value: "1440p" },
                { text: qsTr("2160p (4K)"), value: "2160p" }
            ]
        }
        FormCard.FormDelegateSeparator {
            visible: onChip.visible
        }
        SettingSwitch {
            id: onChip
            text: qsTr("Decode on the graphics chip")
            description: Daemon.hasOldFixes ? qsTr("First update APKLander's version on the page “Waydroid”") : qsTr("If the chip can't, the processor does it")
            key: "performance.video_on_chip"
            visible: Daemon.waydroid !== "original"
        }
    }
    FormCard.FormSectionText {
        text: qsTr("This lets apps play VP9 videos above 1080p.") + " " + (Daemon.waydroid === "original" ? qsTr("YouTube's own app still stops at 1080p, unless you choose APKLander's version on the page “Waydroid”.") + " " : "") + qsTr("Apps notice a change the next time Android starts, so stop Android above when it suits you. On the graphics chip, they take little of the processor. Newer chips by Intel and AMD can do it. Turn it off if videos look wrong or don't play. Without it, 1440p takes about twice as much of the processor as 1080p, and 4K about three times as much. 8K doesn't work.")
    }
    FormCard.FormHeader {
        title: qsTr("While no app is open")
    }
    FormCard.FormCard {
        TimeChoice {
            text: qsTr("Sleep")
            key: "hibernation.sleep_after"
            minutes: [0, 1, 5, 15, 30, 60]
            rightAway: qsTr("As soon as the last app closes")
            after: qsTr("After %1 without an app")
            never: qsTr("Never, keep Android awake")
        }
        FormCard.FormDelegateSeparator {
            visible: onBattery.visible
        }
        SettingSwitch {
            id: onBattery
            text: qsTr("On battery, sleep right away")
            key: "hibernation.sleep_on_battery"
            visible: Daemon.hasBattery || current
        }
        FormCard.FormDelegateSeparator {}
        TimeChoice {
            text: qsTr("Move Android's memory to swap")
            key: "hibernation.after"
            enabled: Daemon.state === Daemon.Running && !Daemon.fixed.includes(key) && page.canSleep
            minutes: [0, 5, 10, 30, 60]
            rightAway: qsTr("As soon as it sleeps")
            after: qsTr("After %1 of sleep")
            never: qsTr("Never")
        }
        FormCard.FormDelegateSeparator {}
        TimeChoice {
            text: qsTr("Stop Android")
            key: "hibernation.stop_after"
            enabled: Daemon.state === Daemon.Running && !Daemon.fixed.includes(key) && page.canSleep
            minutes: [0, 30, 60, 180, 480]
            rightAway: qsTr("As soon as it sleeps")
            after: qsTr("After %1 of sleep")
            never: qsTr("Never")
        }
    }
    FormCard.FormSectionText {
        text: page.canSleep
            ? qsTr("Sleeping pauses all apps, so messages only arrive once you open one. To get them at any time, choose Never. While Android sleeps, it still takes up memory. Moving that to swap makes room for other programs, but the next app takes a bit longer to open. Doing that right away writes a lot to the disk if you open and close apps often. Stopping Android frees everything, but the next app then has to wait until Android has started.")
            : qsTr("Android stays awake, so messages arrive at any time. This takes more memory and battery.")
    }
    FixedNote {
        keys: ["performance.cores", "performance.video", "performance.video_on_chip", "hibernation.sleep_after", "hibernation.sleep_on_battery", "hibernation.after", "hibernation.stop_after"]
    }
}
