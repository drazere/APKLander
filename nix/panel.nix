# The settings panel.
{
  lib,
  stdenv,
  cmake,
  ninja,
  kdePackages,
}:
stdenv.mkDerivation {
  pname = "apklander-settings";
  version = "0.1.2";
  src = lib.fileset.toSource {
    root = ../panel;
    fileset = ../panel;
  };

  nativeBuildInputs = [
    cmake
    ninja
    kdePackages.extra-cmake-modules
    kdePackages.wrapQtAppsHook
  ];
  buildInputs = with kdePackages; [
    qtbase
    qtdeclarative
    qtsvg
    qtwayland
    kirigami
    kirigami-addons
    kcolorscheme
    kwindowsystem
    qqc2-desktop-style
    breeze
    breeze-icons
  ];

  meta = {
    description = "Settings panel for APKLander";
    license = lib.licenses.gpl3Plus;
    platforms = lib.platforms.linux;
    mainProgram = "apklander-settings";
  };
}
