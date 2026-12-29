// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

/// Adds, opens and removes something that APKLander can download by itself.
FormCard.FormCard {
    id: card

    /// What the daemon calls it.
    required property string extra
    required property string packageName
    required property string name
    required property string description
    /// Said before removing it.
    required property string consequence
    /// Said before adding it, if there is something to know.
    property string warning: ""
    /// Why it can't be added right now, or empty.
    property string conflict: ""
    /// Whether it needs APKLander to get newer versions.
    property bool canUpdate: true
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
        enabled: card.installState === "missing" && card.conflict === ""
        text: qsTr("Download and install")
        description: card.conflict
        icon.name: "download-symbolic"
        onClicked: card.warning === "" ? Daemon.add(card.extra) : confirmAdd.open()
    }

    FormCard.AbstractFormDelegate {
        visible: card.installState === "adding" || card.installState === "removing"
        background: null
        contentItem: ColumnLayout {
            readonly property real progress: Daemon.progress[card.extra] ?? 0
            Controls.Label {
                text: parent.progress < 1 ? qsTr("Downloading… %1 %").arg(Math.floor(parent.progress * 100)) : card.installState === "removing" ? qsTr("Android is starting…") : qsTr("Android is setting it up…")
            }
            Controls.ProgressBar {
                Layout.fillWidth: true
                value: parent.progress
                // Nobody knows how long the rest takes.
                indeterminate: value === 0 || value === 1
            }
            Controls.Label {
                // Google Play is another version of all of Android.
                visible: card.extra === "google-play" && text !== ""
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                opacity: 0.7
                font: Kirigami.Theme.smallFont
                text: Daemon.downloadDetails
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
        visible: update.visible
    }
    FormCard.FormButtonDelegate {
        id: update
        visible: card.installState === "installed" && card.canUpdate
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
        id: confirmAdd
        maximumWidth: Kirigami.Units.gridUnit * 24
        parent: card.Controls.Overlay.overlay
        title: qsTr("Install %1?").arg(card.name)
        subtitle: card.warning
        standardButtons: Kirigami.Dialog.Cancel
        customFooterActions: Kirigami.Action {
            text: qsTr("Download and install")
            icon.name: "download-symbolic"
            onTriggered: {
                confirmAdd.close();
                Daemon.add(card.extra);
            }
        }
    }
    Kirigami.PromptDialog {
        id: confirm
        maximumWidth: Kirigami.Units.gridUnit * 24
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
