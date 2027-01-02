# The programs are already without debug information.
%global debug_package %{nil}
# This is for Android, whose libraries don't exist here.
%global __requires_exclude_from ^%{_prefix}/lib/apklander/.*$
%global __provides_exclude_from ^%{_prefix}/lib/apklander/.*$

Name:           apklander
Version:        0.1.6
Release:        1%{?dist}
Summary:        Android apps as normal Linux windows
License:        GPL-3.0-or-later
URL:            https://github.com/drazere/APKLander
Source0:        %{url}/archive/v%{version}/%{name}-%{version}.tar.gz
# The part inside Android comes ready, because building it needs the Android SDK.
Source1:        %{url}/releases/download/v%{version}/apklander-bridge-%{version}.tar.gz
ExclusiveArch:  x86_64

BuildRequires:  cargo >= 1.88
BuildRequires:  cmake
BuildRequires:  extra-cmake-modules
BuildRequires:  gcc-c++
BuildRequires:  cmake(KF6ColorScheme)
BuildRequires:  cmake(KF6Config)
BuildRequires:  cmake(KF6Kirigami)
BuildRequires:  cmake(KF6KirigamiAddons)
BuildRequires:  cmake(KF6WindowSystem)
BuildRequires:  cmake(Qt6DBus)
BuildRequires:  cmake(Qt6Quick)
BuildRequires:  cmake(Qt6QuickControls2)
BuildRequires:  cmake(Qt6Widgets)
BuildRequires:  systemd-rpm-macros

Requires:       waydroid >= 1.6
Requires:       curl
Requires:       diffutils
Requires:       gawk
Requires:       libX11-common
Requires:       polkit
Requires:       unzip
Requires:       util-linux-core
Recommends:     %{name}-settings

%description
Runs Android apps on a Wayland desktop, each in a window of its own, with its
own entry in the menu. Waydroid runs the Android behind it. Most apps for
phones are made for ARM processors, and those work too.

%package settings
Summary:        Settings for APKLander
Requires:       %{name}%{?_isa} = %{version}-%{release}
Requires:       breeze-icon-theme
Requires:       hicolor-icon-theme
Requires:       kf6-kirigami
Requires:       kf6-kirigami-addons
Requires:       kf6-qqc2-desktop-style
Requires:       plasma-breeze-qt6
Requires:       qt6-qtsvg
Requires:       qt6-qtwayland
Recommends:     xdg-desktop-portal

%description settings
Chooses what Android apps can use of the computer, how they look and when
Android sleeps. Also installs app files and app stores.

%prep
%autosetup -n APKLander-%{version} -a 1

%build
cargo build --locked --release --package apklander
%cmake -S panel
%cmake_build

%install
packaging/install %{buildroot} target/release/apklander apklander-bridge-%{version}
%cmake_install
# Fedora's Waydroid only downloads Android for administrators.
sed -i 's/|download@((apklander|original)-)?(vanilla|gapps)//' %{buildroot}%{_datadir}/polkit-1/rules.d/io.github.drazere.APKLander.rules
! grep -q 'gapps' %{buildroot}%{_datadir}/polkit-1/rules.d/io.github.drazere.APKLander.rules

%check
cargo test --locked --release --package apklander

%post
%systemd_post waydroid-container.service
# Puts the new files into Android, which uses them the next time it starts.
apklander-setup update || :

%preun
if [ $1 -eq 0 ]; then
  apklander-setup remove || :
fi

%postun
if [ $1 -eq 0 ]; then
  rm -rf %{_localstatedir}/cache/apklander
fi

%files
%license LICENSE
%doc README.md
%{_bindir}/apklander
%{_bindir}/apklander-setup
%{_prefix}/lib/apklander/
%{_unitdir}/apklander-*.service
%dir %{_unitdir}/waydroid-container.service.d
%{_unitdir}/waydroid-container.service.d/50-apklander.conf
%{_userunitdir}/apklander.service
%{_datadir}/dbus-1/services/io.github.drazere.APKLander.service
%{_datadir}/polkit-1/rules.d/io.github.drazere.APKLander.rules

%files settings
%license LICENSE
%{_bindir}/apklander-settings
%{_datadir}/applications/io.github.drazere.APKLander.desktop
%{_datadir}/icons/hicolor/scalable/apps/io.github.drazere.APKLander.svg
%{_datadir}/mime/packages/io.github.drazere.APKLander.xml

%changelog
* Sat Jan 02 2027 drazere - 0.1.6-1
- Decode VP9 videos on the graphics chip, with APKLander's version of Waydroid
- Show when there is a newer release of APKLander's version, and get it

* Sat Jan 02 2027 drazere - 0.1.5-1
- Let people choose between APKLander's version of Waydroid and the original
- Draw title bars where the desktop doesn't, as on GNOME
- Add "apklander doctor", which looks for the usual reasons for problems
- Keep the open app when other programs use much memory

* Tue Dec 29 2026 drazere - 0.1.4-1
- Show how much memory each app uses, and end apps
- Take back memory that Android doesn't use, in three levels
- Let people turn off apps that came with Android

* Tue Dec 29 2026 drazere - 0.1.3-1
- Add a setting that lets apps play videos in 1440p and 4K
- Wait for the shared storage before opening the first app, because some crashed without it
- Keep the Super key and its shortcuts for the desktop

* Tue Dec 29 2026 drazere - 0.1.2-1
- Let the desktop control what apps play, also with media keys
- Open apps at the size their window will have

* Tue Dec 29 2026 drazere - 0.1.1-1
- Download Android faster, and go on after the connection breaks off
- Show when Android has no internet

* Tue Dec 29 2026 drazere - 0.1.0-1
- First version
