// SPDX-License-Identifier: GPL-3.0-or-later
pragma Singleton

import QtQuick
import org.kde.kirigami as Kirigami

QtObject {
    readonly property font normal: Kirigami.Theme.defaultFont
    // Outside of Plasma, newer versions of Qt can have a "small" font that is larger than the normal one.
    readonly property font small: Kirigami.Theme.smallFont.pointSize < normal.pointSize ? Kirigami.Theme.smallFont : Qt.font({
        family: normal.family,
        pointSize: normal.pointSize * 0.8
    })
}
