// SPDX-License-Identifier: GPL-3.0-or-later
import org.kde.kirigamiaddons.formcard as FormCard
import io.github.drazere.apklander

/// Explains why some of the settings above can't be changed, if that is so.
FormCard.FormSectionText {
    required property list<string> keys

    visible: keys.some(key => Daemon.fixed.includes(key))
    text: qsTr("Some settings are part of this computer's configuration and can't be changed here.")
}
