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
            text: Daemon.android === "starting" ? qsTr("Android is starting…") : Daemon.android === "downloading" ? qsTr("Android is being downloaded…") : isMissing ? qsTr("Android isn't downloaded yet") : qsTr("Android isn't running")
            description: isMissing ? Daemon.downloadProblem : Daemon.problem
            readonly property bool isMissing: Daemon.android === "missing"
        }
        FormCard.FormDelegateSeparator { visible: start.visible }
        FormCard.FormButtonDelegate {
            id: start
            visible: Daemon.android !== "starting" && Daemon.android !== "downloading"
            readonly property bool isMissing: Daemon.state !== Daemon.Stopped && Daemon.android === "missing"
            text: isMissing ? qsTr("Download Android…") : qsTr("Start")
            icon.name: isMissing ? "download-symbolic" : "media-playback-start-symbolic"
            // Asking the daemon for anything starts it.
            onClicked: isMissing ? download.open() : Daemon.state === Daemon.Stopped ? Daemon.load() : Daemon.startAndroid()
        }
    }
    DownloadAndroid {
        id: download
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
        conflict: Daemon.extras["google-play"] === "installed" ? qsTr("Google's own services are installed already") : ""
    }
    FormCard.FormSectionText {
        text: qsTr("After installing it, open it and turn on “Google device registration” and “Cloud Messaging” if your apps should get messages from their servers. Messages only arrive while an Android app is open. Apps that insist on a certified phone, such as many banking apps, don't work with it.")
    }

    ExtraCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        extra: "google-play"
        packageName: "com.android.vending"
        canUpdate: false
        name: qsTr("Google Play")
        description: qsTr("Google's own Play Store and services, in place of microG. Needs a Google account. Not free software")
        warning: {
            const text = qsTr("This replaces Android with a version that has Google's apps, about 1.2 GB. Your apps and their data stay, but all of them are closed until it's done. Google will be able to see what this Android does, as on most phones.");
            return Daemon.extras.microg === "installed" ? text + " " + qsTr("microG will be removed, with the Google accounts in it.") : text;
        }
        consequence: qsTr("This replaces Android with a version that doesn't have Google's apps, about 850 MB. Your other apps and their data stay, but all of them are closed until it's done.")
    }
    FormCard.FormSectionText {
        text: qsTr("Google only lets you sign in after you have registered this Android with it once. Apps that insist on a certified phone, such as many banking apps, probably won't work with this either.")
    }

    FormCard.FormCard {
        id: registration
        Layout.topMargin: Kirigami.Units.gridUnit
        visible: Daemon.extras["google-play"] === "installed"
        FormCard.FormButtonDelegate {
            enabled: Daemon.googleId !== ""
            text: qsTr("Register this Android with Google")
            description: enabled ? qsTr("Copies the number %1 and opens Google's website. Paste the number there and register it. It can take some minutes until you can sign in to the Play Store").arg(Daemon.googleId) : qsTr("Waiting until Google has given this Android a number, which can take a few minutes…")
            icon.name: "internet-services-symbolic"
            onClicked: {
                Daemon.copy(Daemon.googleId);
                Qt.openUrlExternally("https://www.google.com/android/uncertified");
            }
        }
        Timer {
            running: registration.visible && Daemon.googleId === ""
            interval: 5000
            repeat: true
            triggeredOnStart: true
            onTriggered: Daemon.askGoogleId()
        }
    }
}
