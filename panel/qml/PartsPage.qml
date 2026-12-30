// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigami.delegates as Delegates
import io.github.drazere.apklander

Kirigami.ScrollablePage {
    id: page

    title: qsTr("Turn off apps")

    readonly property var unneeded: Daemon.packages.filter(app => app.group === "unneeded")
    readonly property var stillOn: unneeded.filter(app => app.enabled && !Daemon.fixed.includes(settingOf(app.package))).map(app => app.package)
    readonly property var changeable: unneeded.filter(app => !Daemon.fixed.includes(settingOf(app.package))).map(app => app.package)

    function settingOf(packageName: string): string {
        return "apps." + packageName + ".enabled";
    }

    /// Android's names for them don't always say what they do.
    readonly property var descriptions: ({
        "com.google.android.googlequicksearchbox": qsTr("Assistant, Google Search and voice typing"),
        "com.google.android.projection.gearhead": qsTr("Shows apps on the screen of a car"),
        "com.google.android.apps.restore": qsTr("Moves data from an old phone to a new one"),
        "com.stevesoltys.seedvault": qsTr("Backs up phones"),
        "org.calyxos.backup.contacts": qsTr("Backs up contacts to a USB stick"),
        "org.lineageos.waydroidupdater": qsTr("Looks for new versions of Android. They still arrive without it"),
        "org.lineageos.profiles": qsTr("Switches ringtones and the like by place or time"),
        "org.lineageos.backgrounds": qsTr("Wallpapers for a home screen, which you don't see"),
        "com.android.wallpaper": qsTr("Wallpapers for a home screen, which you don't see"),
        "com.android.wallpaper.livepicker": qsTr("Wallpapers for a home screen, which you don't see"),
        "com.android.dreams.basic": qsTr("A screen saver"),
        "com.android.dreams.phototable": qsTr("A screen saver"),
        "com.android.egg": qsTr("The hidden game in Android's settings"),
        "com.android.emergency": qsTr("Your medical information, for the lock screen of a phone"),
        "com.android.nfc": qsTr("Paying and reading tags by holding a phone to them"),
        "com.android.printspooler": qsTr("Lets apps print"),
        "com.android.bips": qsTr("Lets apps print"),
        "com.google.android.printservice.recommendation": qsTr("Lets apps print"),
        "com.android.dynsystem": qsTr("Tries out other versions of Android on a phone"),
        "com.android.simappdialog": qsTr("For the SIM card of a phone"),
        "com.android.hotspot2.osulogin": qsTr("Signs phones in to public Wi-Fi"),
        "com.android.adservices.api": qsTr("Lets apps choose ads by what you like"),
        "com.android.ondevicepersonalization.services": qsTr("Lets apps choose ads by what you like"),
        "com.google.android.apps.googlecamera.fishfood": qsTr("A part of Google's camera, which isn't installed"),
        "com.google.android.feedback": qsTr("Sends reports about crashes to Google"),
        "com.google.android.gms.location.history": qsTr("Keeps a list of the places you were at"),
        "com.google.android.gms.supervision": qsTr("Lets parents watch over a phone"),
        "com.google.android.apps.messaging": qsTr("Text messages, which need a phone number"),
        "com.google.android.ims": qsTr("Used by Messages for chats"),
        "com.google.android.contacts": qsTr("Your address book. Other apps can still read contacts"),
        "com.google.android.syncadapters.calendar": qsTr("Brings in the calendar of your Google account"),
        "com.google.android.tts": qsTr("Reads text out loud, and types what you say"),
        "org.lineageos.aperture": qsTr("Other apps may open it to take a picture"),
        "org.lineageos.eleven": qsTr("Plays music files"),
        "com.android.managedprovisioning": qsTr("Sets up work profiles, which apps like Shelter use too"),
        "com.google.android.configupdater": qsTr("Keeps lists for safe connections up to date"),
        "com.google.android.onetimeinitializer": qsTr("Sets up Google's apps after an update"),
        "com.google.android.partnersetup": qsTr("Tells Google which device its apps came with"),
        "com.google.android.setupwizard": qsTr("Helps to sign in to a Google account")
    })

    actions: [
        Kirigami.Action {
            text: page.stillOn.length > 0 ? qsTr("Turn off unneeded") : qsTr("Turn unneeded on")
            icon.name: page.stillOn.length > 0 ? "system-shutdown-symbolic" : "edit-undo-symbolic"
            tooltip: page.stillOn.length > 0 ? qsTr("Turn off everything that has no use on a computer") : qsTr("Turn everything in that group on again")
            enabled: page.changeable.length > 0
            onTriggered: page.stillOn.length > 0 ? Daemon.setEnabled(page.stillOn, false) : Daemon.setEnabled(page.changeable, true)
        },
        Kirigami.Action {
            text: qsTr("Add…")
            icon.name: "list-add-symbolic"
            tooltip: qsTr("Turn off another app")
            enabled: Daemon.packages.length > 0
            onTriggered: page.Kirigami.PageStack.push(Qt.createComponent("io.github.drazere.apklander", "TurnOffPage"))
        }
    ]

    Component.onCompleted: Daemon.loadPackages()
    Connections {
        target: Daemon
        // Also after Android has started, and when a setting was changed somewhere else.
        function onAppsChanged(): void {
            Daemon.loadPackages();
        }
    }

    ListView {
        id: view

        model: PackageList {
            packages: Daemon.packages
        }
        currentIndex: -1

        header: Controls.Label {
            width: ListView.view.width
            visible: view.count > 0
            padding: Kirigami.Units.largeSpacing
            wrapMode: Text.Wrap
            color: Kirigami.Theme.disabledTextColor
            text: qsTr("An app that is off can't run and uses no memory. It keeps its data for when you turn it on again. What Android needs to work isn't listed here.")
        }

        section.property: "group"
        section.delegate: Kirigami.ListSectionHeader {
            required property string section
            width: ListView.view.width
            text: section === "unneeded" ? qsTr("No use on a computer") : section === "optional" ? qsTr("If you don't use them") : section === "careful" ? qsTr("Careful, other apps may need them") : qsTr("Added by you")
        }

        delegate: Controls.SwitchDelegate {
            id: row

            required property string packageName
            required property string name
            required property bool isOn

            width: ListView.view.width
            text: name
            enabled: !Daemon.fixed.includes(page.settingOf(packageName))
            checked: isOn
            // The first click removes the binding above.
            onIsOnChanged: checked = isOn
            onToggled: Daemon.setEnabled([packageName], checked)

            contentItem: RowLayout {
                spacing: 0
                Delegates.TitleSubtitle {
                    subtitleFont: Fonts.small
                    Layout.fillWidth: true
                    // The switch is there.
                    Layout.rightMargin: row.indicator.width + row.spacing
                    title: row.name
                    subtitle: page.descriptions[row.packageName] ?? row.packageName
                }
            }

            Connections {
                target: Daemon
                function onFailed(): void {
                    row.checked = row.isOn;
                }
            }
        }

        Kirigami.PlaceholderMessage {
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 4
            visible: view.count === 0
            icon.name: "system-shutdown-symbolic"
            text: Daemon.android === "starting" ? qsTr("Android is starting") : qsTr("Android isn't running")
            explanation: qsTr("APKLander only knows what is installed once Android has started.")
        }
    }
}
