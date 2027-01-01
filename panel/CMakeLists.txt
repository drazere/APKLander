# SPDX-License-Identifier: GPL-3.0-or-later
cmake_minimum_required(VERSION 3.22)
project(apklander-settings LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_AUTOMOC ON)
add_compile_options(-Wall -Wextra)

find_package(ECM 6.5 REQUIRED NO_MODULE)
list(APPEND CMAKE_MODULE_PATH ${ECM_MODULE_PATH})
include(KDEInstallDirs)

find_package(Qt6 6.8 REQUIRED COMPONENTS DBus Quick QuickControls2 Widgets)
find_package(KF6 6.5 REQUIRED COMPONENTS ColorScheme Kirigami WindowSystem)
find_package(KF6KirigamiAddons 1.4 REQUIRED)
qt_policy(SET QTP0001 NEW)
qt_policy(SET QTP0004 NEW)

qt_add_executable(apklander-settings
  src/main.cpp
  src/appfile.cpp src/appfile.h
  src/colors.cpp src/colors.h
  src/daemon.cpp src/daemon.h
  src/lists.cpp src/lists.h
)
set_source_files_properties(qml/Fonts.qml PROPERTIES QT_QML_SINGLETON_TYPE TRUE)
qt_add_qml_module(apklander-settings
  URI io.github.drazere.apklander
  # Only for qmllint, on systems that keep every library in a folder of its own.
  IMPORT_PATH ${LINT_IMPORT_PATH}
  # That is about linking QML plugins into the program, which only static builds of Qt do.
  NO_IMPORT_SCAN
  QML_FILES
    qml/Main.qml
    qml/AppsPage.qml
    qml/AppPage.qml
    qml/InstallPage.qml
    qml/StoresPage.qml
    qml/ExtraCard.qml
    qml/MemoryPage.qml
    qml/PartsPage.qml
    qml/TurnOffPage.qml
    qml/LookPage.qml
    qml/InputPage.qml
    qml/PrivacyPage.qml
    qml/PerformancePage.qml
    qml/WaydroidPage.qml
    qml/FixedNote.qml
    qml/TimeZonePage.qml
    qml/AppIcon.qml
    qml/Fonts.qml
    qml/LiveSwitch.qml
    qml/SettingSwitch.qml
    qml/SettingChoice.qml
    qml/TimeChoice.qml
    qml/Confirm.qml
    qml/DownloadAndroid.qml
)
target_include_directories(apklander-settings PRIVATE src)
target_link_libraries(apklander-settings PRIVATE
  Qt6::DBus Qt6::Quick Qt6::QuickControls2 Qt6::Widgets
  KF6::ColorScheme KF6::WindowSystem
)

install(TARGETS apklander-settings ${KDE_INSTALL_TARGETS_DEFAULT_ARGS})
install(FILES data/io.github.drazere.APKLander.desktop DESTINATION ${KDE_INSTALL_APPDIR})
install(FILES data/io.github.drazere.APKLander.svg DESTINATION ${KDE_INSTALL_FULL_ICONDIR}/hicolor/scalable/apps)
install(FILES data/io.github.drazere.APKLander.xml DESTINATION ${KDE_INSTALL_MIMEDIR})
