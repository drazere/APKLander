// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

FormCard.FormCardPage {
    title: qsTr("Privacy")

    FormCard.FormHeader {
        title: qsTr("What Android apps can use")
    }
    FormCard.FormCard {
        SettingSwitch {
            text: qsTr("Internet")
            description: qsTr("Can also be turned off for a single app, on its page")
            key: "network.internet"
        }
        FormCard.FormDelegateSeparator {}
        SettingSwitch {
            text: qsTr("Camera")
            key: "devices.camera"
        }
        FormCard.FormDelegateSeparator {}
        SettingSwitch {
            text: qsTr("Microphone")
            key: "devices.microphone"
        }
        FormCard.FormDelegateSeparator {}
        SettingSwitch {
            text: qsTr("Location")
            key: "devices.location"
        }
    }
    FormCard.FormSectionText {
        text: qsTr("Apps still have to ask for the camera, microphone and location before they can use them.")
    }

    FormCard.FormHeader {
        title: qsTr("Notifications")
    }
    FormCard.FormCard {
        SettingSwitch {
            text: qsTr("Show notifications of apps")
            description: qsTr("Can also be turned off for a single app, on its page")
            key: "sharing.notifications"
        }
    }
    FormCard.FormSectionText {
        text: Daemon.settings["hibernation.after"] === "never"
            ? qsTr("Android stays awake without an open app, so they arrive at any time.")
            : qsTr("They only arrive while an app is open, because Android sleeps otherwise. To get them at any time, keep Android awake under Performance, Hibernation.")
    }

    FormCard.FormHeader {
        title: qsTr("Clipboard")
    }
    FormCard.FormCard {
        SettingChoice {
            text: qsTr("Share copied text")
            key: "sharing.clipboard"
            choices: [
                { text: qsTr("Between the desktop and apps"), value: "both" },
                { text: qsTr("Only from the desktop to apps"), value: "to_apps" },
                { text: qsTr("Only from apps to the desktop"), value: "from_apps" },
                { text: qsTr("Never"), value: "off" }
            ]
        }
    }
    FormCard.FormSectionText {
        text: qsTr("An app gets what you copied on the desktop as soon as you use its window, also if it's a password.")
    }

    FixedNote {
        keys: ["sharing.notifications", "sharing.clipboard", "network.internet", "devices.camera", "devices.microphone", "devices.location"]
    }
}
