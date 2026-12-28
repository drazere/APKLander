# SPDX-License-Identifier: GPL-3.0-or-later
# Reads the number that Google knows this Android by, which people need to register it. Only root may do that, so
# Android's init runs this when APKLander's part inside Android asks. See apklander.rc.
umask 027
/system/bin/sqlite3 'file:/data/data/com.google.android.gsf/databases/gservices.db?mode=ro' \
  "SELECT value FROM main WHERE name = 'android_id'" >/data/local/apklander/google-id
setprop apklander.google_id read
