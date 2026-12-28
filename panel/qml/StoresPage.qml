// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

FormCard.FormCardPage {
    title: qsTr("App stores")

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        visible: Daemon.android !== "running"
        FormCard.FormTextDelegate {
            text: Daemon.android === "starting" ? qsTr("Android is starting…") : qsTr("Android isn't running")
            description: Daemon.problem
        }
        FormCard.FormDelegateSeparator { visible: start.visible }
        FormCard.FormButtonDelegate {
            id: start
            visible: Daemon.android !== "starting"
            text: qsTr("Start")
            icon.name: "media-playback-start-symbolic"
            // Asking the daemon for anything starts it.
            onClicked: Daemon.state === Daemon.Stopped ? Daemon.load() : Daemon.startAndroid()
        }
    }

    ExtraCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        extra: "aurora-store"
        packageName: "com.aurora.store"
        name: qsTr("Aurora Store")
        description: qsTr("The apps from Google Play, also those for ARM processors. Works without a Google account. Free software")
        consequence: qsTr("Apps that you installed with it stay, but don't get updates any more.")
    }
    FormCard.FormSectionText {
        text: qsTr("Choose “Anonymous” when it asks for an account. Google doesn't support Aurora Store, and some people report that accounts were blocked after using them with it. It can also stop working for a while when Google changes something.")
    }

    ExtraCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        extra: "microg"
        packageName: "com.google.android.gms"
        name: qsTr("microG")
        description: qsTr("Replaces Google's services, which many apps need for maps, signing in or messages. About 110 MB. Free software")
        consequence: qsTr("This also removes the Google accounts in it. Apps that need Google's services will stop working properly.")
    }
    FormCard.FormSectionText {
        text: qsTr("After installing it, open it and turn on “Google device registration” and “Cloud Messaging” if your apps should get messages from their servers. Messages only arrive while an Android app is open. Apps that insist on a certified phone, such as many banking apps, don't work with it.")
    }
}
