// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls as Controls
import org.kde.kirigami as Kirigami

/// Asks before doing something that can't be undone or that people may not expect.
Kirigami.PromptDialog {
    id: dialog

    required property string action
    required property string actionIcon
    signal confirmed

    parent: Controls.Overlay.overlay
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
