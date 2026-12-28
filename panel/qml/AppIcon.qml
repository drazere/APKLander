// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick

/// An app's icon. Unlike Kirigami's Icon, this loads the file again when its address changes.
Item {
    required property real size
    property alias source: image.source

    implicitWidth: size
    implicitHeight: size

    Image {
        id: image
        anchors.fill: parent
        sourceSize: Qt.size(width * Screen.devicePixelRatio, height * Screen.devicePixelRatio)
        asynchronous: true
        // Keeps the old one until the new one is there.
        retainWhileLoading: true
    }
}
