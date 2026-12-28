// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

FormCard.FormCardPage {
    title: qsTr("Performance")

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        SettingChoice {
            text: qsTr("CPU cores")
            key: "performance.cores"
            // One less than there are, because the first choice already means all of them.
            choices: [{ text: qsTr("All (%1)").arg(Daemon.cores), value: "all" }]
                .concat(Array.from({ length: Daemon.cores - 1 }, (_, index) => ({ text: String(index + 1), value: index + 1 })))
        }
    }
    FormCard.FormSectionText {
        text: qsTr("All of Android shares these cores. Fewer keep the computer cooler and faster for other programs, but games and videos may stutter. ARM apps that are already open have to be opened again to notice the change.")
    }
    FixedNote {
        keys: ["performance.cores"]
    }
}
