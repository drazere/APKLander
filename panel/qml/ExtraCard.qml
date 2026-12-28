// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

/// Adds, opens and removes one of the apps that APKLander can download by itself.
FormCard.FormCard {
    id: card

    /// What the daemon calls it.
    required property string extra
    required property string packageName
    required property string name
    required property string description
    /// Said before removing it.
    required property string consequence
    /// "unknown" until Android runs.
    readonly property string installState: Daemon.extras[extra] ?? "unknown"

    FormCard.FormTextDelegate {
        text: card.name
        description: card.description
        trailing: Kirigami.Icon {
            visible: card.installState === "installed"
            source: "emblem-ok-symbolic"
            implicitWidth: Kirigami.Units.iconSizes.small
            implicitHeight: Kirigami.Units.iconSizes.small
            Accessible.name: qsTr("Installed")
        }
    }
    FormCard.FormDelegateSeparator {}

    FormCard.FormButtonDelegate {
        visible: card.installState === "missing" || card.installState === "unknown"
        enabled: card.installState === "missing"
        text: qsTr("Download and install")
        icon.name: "download-symbolic"
        onClicked: Daemon.add(card.extra)
    }

    FormCard.AbstractFormDelegate {
        visible: card.installState === "adding"
        background: null
        contentItem: ColumnLayout {
            readonly property real progress: Daemon.progress[card.extra] ?? 0
            Controls.Label {
                text: parent.progress < 1 ? qsTr("Downloading… %1 %").arg(Math.floor(parent.progress * 100)) : qsTr("Android is setting it up…")
            }
            Controls.ProgressBar {
                Layout.fillWidth: true
                value: parent.progress
                // Nobody knows how long the rest takes.
                indeterminate: value === 0 || value === 1
            }
        }
    }

    FormCard.FormButtonDelegate {
        visible: card.installState === "installed"
        text: qsTr("Open")
        icon.name: "media-playback-start-symbolic"
        onClicked: Daemon.open(card.packageName, card.Window.window)
    }
    FormCard.FormDelegateSeparator {
        visible: remove.visible
    }
    FormCard.FormButtonDelegate {
        visible: card.installState === "installed"
        text: qsTr("Update")
        icon.name: "update-none-symbolic"
        onClicked: Daemon.add(card.extra)
    }
    FormCard.FormDelegateSeparator {
        visible: remove.visible
    }
    FormCard.FormButtonDelegate {
        id: remove
        visible: card.installState === "installed"
        text: qsTr("Remove…")
        icon.name: "edit-delete-symbolic"
        onClicked: confirm.open()
    }

    Kirigami.PromptDialog {
        id: confirm
        parent: card.Controls.Overlay.overlay
        title: qsTr("Remove %1?").arg(card.name)
        subtitle: card.consequence
        standardButtons: Kirigami.Dialog.Cancel
        customFooterActions: Kirigami.Action {
            text: qsTr("Remove")
            icon.name: "edit-delete-symbolic"
            onTriggered: {
                confirm.close();
                Daemon.remove(card.extra);
            }
        }
    }
}
