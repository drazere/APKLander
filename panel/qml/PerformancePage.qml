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

    Timer {
        // Only while someone can see it.
        running: page.isCurrentPage && page.Window.visibility !== Window.Minimized
        interval: 1000
        repeat: true
        triggeredOnStart: true
        onTriggered: Daemon.measureCpu()
    }

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        FormCard.FormTextDelegate {
            text: qsTr("Right now")
            description: {
                const cpu = Daemon.cpu;
                if (Daemon.android === "starting") {
                    return qsTr("Android is starting");
                }
                if (cpu.allowed === undefined) {
                    return qsTr("Android isn't running");
                }
                const allowed = qsTr("Android may use %1 of %2 cores").arg(cpu.allowed).arg(Daemon.cores);
                if (cpu.asleep) {
                    return qsTr("%1, and is asleep until you open an app").arg(allowed);
                }
                return cpu.busy === undefined ? allowed : qsTr("%1, and is using %2").arg(allowed).arg(cpu.busy.toLocaleString(Qt.locale(), "f", 1));
            }
        }
        FormCard.FormDelegateSeparator {}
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
    FixedNote {
        keys: ["performance.cores"]
    }
}
