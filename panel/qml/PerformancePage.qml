// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

FormCard.FormCardPage {
    id: page

    title: qsTr("Performance")

    function gigabytes(bytes: real): string {
        return qsTr("%1 GB").arg((bytes / 1024 ** 3).toLocaleString(Qt.locale(), "f", 1));
    }

    function afterMinutes(minutes: var): string {
        if (minutes === 1) {
            return qsTr("After 1 minute without an app");
        }
        if (minutes === 60) {
            return qsTr("After 1 hour without an app");
        }
        const text = minutes % 60 ? qsTr("After %1 minutes without an app") : qsTr("After %1 hours without an app");
        return text.arg(minutes % 60 ? minutes : minutes / 60);
    }

    function times(minutes: var): var {
        return minutes.map(value => ({ text: afterMinutes(value), value })).concat({ text: qsTr("Never"), value: "never" });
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
                return swap < 0.05 * 1024 ** 3 ? page.gigabytes(memory) : qsTr("%1, and %2 in swap").arg(page.gigabytes(memory)).arg(page.gigabytes(swap));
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
        title: qsTr("Hibernation")
    }
    FormCard.FormCard {
        SettingChoice {
            text: qsTr("Move Android's memory to swap")
            key: "hibernation.after"
            describe: page.afterMinutes
            choices: page.times([5, 10, 30, 60])
        }
        FormCard.FormDelegateSeparator {}
        SettingChoice {
            text: qsTr("Stop Android")
            key: "hibernation.stop_after"
            describe: page.afterMinutes
            choices: page.times([30, 60, 180, 480])
        }
    }
    FormCard.FormSectionText {
        text: qsTr("Android is paused while no app is open or doing something, but it still takes up memory. Moving that to swap makes room for other programs, and the next app takes about a second longer to open. Stopping Android frees everything, but the next app then has to wait until Android has started.")
    }
    FixedNote {
        keys: ["performance.cores", "hibernation.after", "hibernation.stop_after"]
    }
}
