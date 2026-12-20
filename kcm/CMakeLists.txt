# The System Settings page for NebulaKeys. Built by install/install.sh when
# cmake and the KDE development packages are present (cmake, a C++ compiler,
# extra-cmake-modules, KF6 KCMUtils + I18n, Qt6 Quick/Qml).

cmake_minimum_required(VERSION 3.16)
set(QT_MIN_VERSION "6.5.0")
set(KF6_MIN_VERSION "6.0.0")
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED TRUE)

project(kcm_nebulakeys)

find_package(ECM ${KF6_MIN_VERSION} REQUIRED NO_MODULE)
set(CMAKE_MODULE_PATH ${ECM_MODULE_PATH})

include(KDEInstallDirs)
include(KDECompilerSettings NO_POLICY_SCOPE)
include(KDECMakeSettings)

find_package(Qt6 ${QT_MIN_VERSION} CONFIG REQUIRED Core Quick Gui Qml DBus)
find_package(KF6 ${KF6_MIN_VERSION} REQUIRED COMPONENTS
    Config
    CoreAddons
    KCMUtils
    I18n
)

kcmutils_add_qml_kcm(kcm_nebulakeys)
target_sources(kcm_nebulakeys PRIVATE
    kcm_nebulakeys.cpp
    kcm_nebulakeys.h
)
target_link_libraries(kcm_nebulakeys PRIVATE
    Qt6::Core
    Qt6::Gui
    Qt6::Quick
    Qt6::Qml
    Qt6::DBus
    KF6::ConfigCore
    KF6::CoreAddons
    KF6::I18n
    KF6::KCMUtilsQuick
)
