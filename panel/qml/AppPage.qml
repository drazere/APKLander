// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

FormCard.FormCardPage {
    id: page

    required property string packageName
    readonly property var app: Daemon.apps[packageName] ?? null
    /// Keeps the name while the page closes after uninstalling.
    property string name: ""
    readonly property bool allOffline: Daemon.settings["network.internet"] === false
    readonly property string internetKey: "apps." + packageName + ".internet"
    readonly property string notificationsKey: "apps." + packageName + ".notifications"
    /// What kind of processor the app is made for, by Android's name for it.
    readonly property var processors: ({
        "x86_64": qsTr("x86, 64-bit. Runs directly on this computer"),
        "x86": qsTr("x86, 32-bit. Runs directly on this computer"),
        "arm64-v8a": qsTr("ARMv8, 64-bit. Runs through the ARM translator"),
        "armeabi-v7a": qsTr("ARMv7, 32-bit. Runs through the ARM translator"),
        "armeabi": qsTr("ARM, 32-bit. Runs through the ARM translator"),
        "": qsTr("Any processor. Runs directly on this computer")
    })

    title: name

    onAppChanged: {
        if (app) {
            name = app.name;
        } else if (Daemon.state === Daemon.Running) {
            Kirigami.PageStack.pop();
        }
    }

    actions: [
        Kirigami.Action {
            text: qsTr("Open")
            icon.name: "media-playback-start-symbolic"
            enabled: page.app
            onTriggered: Daemon.open(page.packageName, page.Window.window)
        },
        Kirigami.Action {
            text: qsTr("Stop")
            icon.name: "media-playback-stop-symbolic"
            tooltip: qsTr("End the app, including anything it does in the background")
            enabled: page.app
            onTriggered: Daemon.stop(page.packageName)
        }
    ]

    RowLayout {
        Layout.alignment: Qt.AlignHCenter
        Layout.topMargin: Kirigami.Units.gridUnit
        spacing: Kirigami.Units.gridUnit
        AppIcon {
            source: page.app?.icon ?? ""
            size: Kirigami.Units.iconSizes.huge
        }
        ColumnLayout {
            spacing: 0
            Kirigami.Heading {
                text: page.name
                textFormat: Text.PlainText
            }
            Kirigami.SelectableLabel {
                text: page.packageName
                color: Kirigami.Theme.disabledTextColor
            }
        }
    }

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        LiveSwitch {
            text: qsTr("Internet")
            description: page.allOffline ? qsTr("Off for all apps, see Privacy") : ""
            enabled: page.app && !page.allOffline && !Daemon.fixed.includes(page.internetKey)
            current: page.app?.internet ?? false
            onChangeRequested: on => Daemon.set(page.internetKey, on)
        }
        FormCard.FormDelegateSeparator {}
        LiveSwitch {
            text: qsTr("Notifications")
            description: Daemon.settings["sharing.notifications"] === false ? qsTr("Off for all apps, see Privacy") : ""
            enabled: page.app && Daemon.settings["sharing.notifications"] !== false && !Daemon.fixed.includes(page.notificationsKey)
            current: page.app?.notifications ?? false
            onChangeRequested: on => Daemon.set(page.notificationsKey, on)
        }
        FormCard.FormDelegateSeparator {}
        LiveSwitch {
            text: qsTr("Show in the app menu")
            enabled: page.app
            current: page.app?.shown ?? false
            onChangeRequested: on => Daemon.showInMenu(page.packageName, on)
        }
    }
    FixedNote {
        keys: [page.internetKey, page.notificationsKey]
    }

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        visible: processor.description !== ""
        FormCard.FormTextDelegate {
            id: processor
            text: qsTr("Made for")
            description: page.processors[page.app?.abi] ?? page.app?.abi ?? ""
        }
    }

    FormCard.FormCard {
        Layout.topMargin: Kirigami.Units.gridUnit
        FormCard.FormButtonDelegate {
            text: qsTr("Delete the app's data…")
            description: qsTr("Accounts, settings and files it has saved")
            icon.name: "edit-clear-history-symbolic"
            enabled: page.app
            onClicked: confirmClear.open()
        }
        FormCard.FormDelegateSeparator { visible: uninstall.visible }
        FormCard.FormButtonDelegate {
            id: uninstall
            text: qsTr("Uninstall…")
            icon.name: "edit-delete-symbolic"
            visible: !(page.app?.system ?? true)
            onClicked: confirmUninstall.open()
        }
    }

    component Confirm: Kirigami.PromptDialog {
        id: dialog
        required property string action
        required property string actionIcon
        signal confirmed
        parent: page.Controls.Overlay.overlay
        maximumWidth: Kirigami.Units.gridUnit * 24
        standardButtons: Kirigami.Dialog.Cancel
        customFooterActions: Kirigami.Action {
            text: dialog.action
            icon.name: dialog.actionIcon
            onTriggered: {
                dialog.close();
                dialog.confirmed();
            }
        }
    }

    Confirm {
        id: confirmClear
        title: qsTr("Delete the data of %1?").arg(page.name)
        subtitle: qsTr("The app will be like newly installed, and you will be signed out of it. This can't be undone.")
        action: qsTr("Delete data")
        actionIcon: "edit-clear-history-symbolic"
        onConfirmed: Daemon.clearData(page.packageName)
    }
    Confirm {
        id: confirmUninstall
        title: qsTr("Uninstall %1?").arg(page.name)
        subtitle: qsTr("This also deletes its data and can't be undone.")
        action: qsTr("Uninstall")
        actionIcon: "edit-delete-symbolic"
        onConfirmed: Daemon.uninstall(page.packageName)
    }
}
