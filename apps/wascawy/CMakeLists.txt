# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

cmake_minimum_required(VERSION 3.22)
# The app version, shown in About and the macOS bundle.
project(wascawy VERSION 0.1.0 LANGUAGES CXX)
# APPLE covers iOS too; MACOS is the Mac only.
if(APPLE AND NOT IOS)
    set(MACOS ON)
endif()
if(MACOS)
    enable_language(OBJCXX)
endif()

# QRhi (<rhi/qrhi.h>) is semi-public and needs GuiPrivate; that's deliberate.
set(QT_NO_PRIVATE_MODULE_WARNING ON)
find_package(Qt6 6.8 REQUIRED COMPONENTS Quick QuickControls2 ShaderTools GuiPrivate)
qt_standard_project_setup(REQUIRES 6.8)

# ---- Rust engine via Corrosion + cxx ----------------------------------------
include(FetchContent)
FetchContent_Declare(Corrosion
    GIT_REPOSITORY https://github.com/corrosion-rs/corrosion.git
    GIT_TAG v0.5.2)
FetchContent_MakeAvailable(Corrosion)

set(REPO_ROOT ${CMAKE_CURRENT_SOURCE_DIR}/../..)
corrosion_import_crate(MANIFEST_PATH ${REPO_ROOT}/Cargo.toml CRATES wascawy-ffi)
corrosion_add_cxxbridge(wy_bridge CRATE wascawy_ffi FILES lib.rs)
# Android: the cc crate (building cxx's C++ in cargo) passes clang an
# unversioned --target, which the NDK rejects; append the API level.
if(ANDROID)
    string(REPLACE "-" "_" _rust_target_var "${Rust_CARGO_TARGET_CACHED}")
    set(_android_target "--target=${Rust_CARGO_TARGET_CACHED}${ANDROID_PLATFORM_LEVEL}")
    corrosion_set_env_vars(wascawy_ffi
        "CFLAGS_${_rust_target_var}=${_android_target}"
        "CXXFLAGS_${_rust_target_var}=${_android_target}")
endif()

# ---- App --------------------------------------------------------------------
# The canvas and renderer, shared by the app and its tests.
set(CANVAS_SOURCES doccanvas.h doccanvas.cpp scenerenderer.h scenerenderer.cpp thumbnails.h thumbnails.cpp exportimage.h exportimage.cpp
    fileopener.h fileopener.cpp)
if(MACOS)
    list(APPEND CANVAS_SOURCES macpen.h macpen.mm macmenu.h macmenu.mm)
endif()

function(wascawy_add_shaders target)
    qt_add_shaders(${target} "shaders"
        PREFIX "/shaders"
        BASE ${CMAKE_CURRENT_SOURCE_DIR}/shaders
        GLSL "330,300es"
        HLSL 50
        MSL 12
        FILES
            shaders/marker.vert shaders/marker.frag
            shaders/chisel.vert shaders/chisel.frag
            shaders/pencil.vert shaders/pencil.frag
            shaders/fill.vert shaders/fill.frag
            shaders/quad.vert shaders/copy.frag
            shaders/image.vert shaders/image.frag shaders/paper.frag
            shaders/layer.vert shaders/layer.frag)
endfunction()

# The icon: macOS bundle icon, Windows resource, PNGs for Qt's window icon.
# Regenerate them from icons/wascawy.svg with icons/make-icons.sh.
set(APP_ICON_SOURCES)
if(MACOS)
    set(APP_ICON_SOURCES icons/wascawy.icns)
    set_source_files_properties(icons/wascawy.icns PROPERTIES MACOSX_PACKAGE_LOCATION Resources)
elseif(WIN32)
    set(APP_ICON_SOURCES wascawy.rc)
endif()

set(PLATFORM_SOURCES)
if(ANDROID)
    set(PLATFORM_SOURCES androidback.h androidback.cpp)
endif()

qt_add_executable(wascawy MACOSX_BUNDLE main.cpp ${APP_ICON_SOURCES} ${PLATFORM_SOURCES})

qt_add_qml_module(wascawy
    URI Wascawy
    QML_FILES Main.qml Panels.qml KPanel.qml KIcon.qml KButton.qml KSlider.qml KRangeSlider.qml KField.qml
        ToolStrip.qml BrushPanel.qml ColorPanel.qml LayersPanel.qml ShortcutSheet.qml ExportDialog.qml PreferencesDialog.qml
        theme.js icons.js presets.js palettes.js panels.js
    SOURCES ${CANVAS_SOURCES} brushpreview.h brushpreview.cpp devreload.h devreload.cpp)

# Roboto, the typeface Mischief uses (Apache 2.0, from googlefonts/roboto-2).
qt_add_resources(wascawy "fonts" PREFIX "/" FILES fonts/Roboto-Regular.ttf)
qt_add_resources(wascawy "icons" PREFIX "/" FILES
    icons/png/wascawy-16.png icons/png/wascawy-32.png icons/png/wascawy-48.png icons/png/wascawy-64.png
    icons/png/wascawy-128.png icons/png/wascawy-256.png icons/png/wascawy-512.png)

wascawy_add_shaders(wascawy)

target_link_libraries(wascawy PRIVATE Qt6::Quick Qt6::QuickControls2 Qt6::GuiPrivate wy_bridge)
target_compile_definitions(wascawy PRIVATE WASCAWY_VERSION="${PROJECT_VERSION}")
set_target_properties(wascawy PROPERTIES
    MACOSX_BUNDLE_BUNDLE_NAME Wascawy
    MACOSX_BUNDLE_GUI_IDENTIFIER io.github.wascawy.Wascawy
    MACOSX_BUNDLE_SHORT_VERSION_STRING ${PROJECT_VERSION}
    MACOSX_BUNDLE_BUNDLE_VERSION ${PROJECT_VERSION})
if(MACOS)
    set_target_properties(wascawy PROPERTIES
        MACOSX_BUNDLE_ICON_FILE wascawy.icns
        # Qt's template plus .art as a document type.
        MACOSX_BUNDLE_INFO_PLIST ${CMAKE_CURRENT_SOURCE_DIR}/Info.plist.in)
endif()

# iPadOS: iPad only for now. Signing is Xcode's automatic signing with the
# team in WASCAWY_IOS_TEAM (a free personal team will do for your own
# iPad); the simulator needs none.
if(IOS)
    set(WASCAWY_IOS_TEAM "" CACHE STRING "Apple development team ID for signing")
    set_target_properties(wascawy PROPERTIES
        XCODE_ATTRIBUTE_PRODUCT_BUNDLE_IDENTIFIER io.github.wascawy.Wascawy
        XCODE_ATTRIBUTE_TARGETED_DEVICE_FAMILY 2
        XCODE_ATTRIBUTE_CODE_SIGN_STYLE Automatic
        XCODE_ATTRIBUTE_DEVELOPMENT_TEAM "${WASCAWY_IOS_TEAM}"
        MACOSX_BUNDLE_INFO_PLIST ${CMAKE_CURRENT_SOURCE_DIR}/ios/Info.plist.in
        # The icon, from the asset catalog (icons/make-icons.sh).
        XCODE_ATTRIBUTE_ASSETCATALOG_COMPILER_APPICON_NAME AppIcon)
    target_sources(wascawy PRIVATE ios/Assets.xcassets)
    set_source_files_properties(ios/Assets.xcassets PROPERTIES MACOSX_PACKAGE_LOCATION Resources)
endif()

# macOS: pen pressure for pen input that arrives as mouse events (Sidecar).
if(MACOS)
    target_link_libraries(wascawy PRIVATE "-framework AppKit")
endif()

# Android: the package name is the app ID.
if(ANDROID)
    set_target_properties(wascawy PROPERTIES
        QT_ANDROID_PACKAGE_NAME io.github.wascawy.Wascawy
        QT_ANDROID_APP_NAME Wascawy
        QT_ANDROID_VERSION_NAME ${PROJECT_VERSION}
        # android/res: the adaptive launcher icon (icons/svg2vector.py).
        QT_ANDROID_PACKAGE_SOURCE_DIR ${CMAKE_CURRENT_SOURCE_DIR}/android
        QT_ANDROID_APP_ICON "@mipmap/ic_launcher")
    # Only the plugins it uses: Export writes PNG (built in) and JPEG, the
    # panels' icons are SVG; imported images are decoded in Rust. No QML
    # debugging, TLS or network status.
    qt_import_plugins(wascawy
        INCLUDE_BY_TYPE imageformats Qt6::QJpegPlugin Qt6::QSvgPlugin
        EXCLUDE_BY_TYPE qmltooling tls networkinformation)
endif()

# ---- Install (Linux): binary, .desktop file, MIME type, metainfo and icons ---
if(UNIX AND NOT APPLE)
    include(GNUInstallDirs)
    install(TARGETS wascawy RUNTIME DESTINATION ${CMAKE_INSTALL_BINDIR})
    install(FILES io.github.wascawy.Wascawy.desktop DESTINATION ${CMAKE_INSTALL_DATADIR}/applications)
    # The .art file type. Packages run update-mime-database on install;
    # after a plain cmake --install, run it on <prefix>/share/mime.
    install(FILES io.github.wascawy.Wascawy.xml DESTINATION ${CMAKE_INSTALL_DATADIR}/mime/packages)
    # AppStream metadata (software centres, Flathub).
    install(FILES io.github.wascawy.Wascawy.metainfo.xml DESTINATION ${CMAKE_INSTALL_DATADIR}/metainfo)
    install(FILES icons/wascawy.svg DESTINATION ${CMAKE_INSTALL_DATADIR}/icons/hicolor/scalable/apps
        RENAME io.github.wascawy.Wascawy.svg)
    foreach(size 16 32 48 64 128 256 512)
        install(FILES icons/png/wascawy-${size}.png
            DESTINATION ${CMAKE_INSTALL_DATADIR}/icons/hicolor/${size}x${size}/apps
            RENAME io.github.wascawy.Wascawy.png)
    endforeach()
endif()

# ---- Tests ------------------------------------------------------------------
# ctest --test-dir target/wascawy-build
if(ANDROID OR IOS)
    set(WASCAWY_TESTS_DEFAULT OFF)
else()
    set(WASCAWY_TESTS_DEFAULT ON)
endif()
option(WASCAWY_TESTS "Build the canvas and renderer tests" ${WASCAWY_TESTS_DEFAULT})
if(WASCAWY_TESTS)
    enable_testing()
    find_package(Qt6 REQUIRED COMPONENTS Test)
    qt_add_executable(tst_canvas tests/tst_canvas.cpp ${CANVAS_SOURCES})
    target_include_directories(tst_canvas PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
    target_compile_definitions(tst_canvas PRIVATE WASCAWY_SOURCE_DIR="${CMAKE_CURRENT_SOURCE_DIR}")
    wascawy_add_shaders(tst_canvas)
    target_link_libraries(tst_canvas PRIVATE Qt6::Quick Qt6::Qml Qt6::GuiPrivate Qt6::Test wy_bridge)
    if(MACOS)
        target_link_libraries(tst_canvas PRIVATE "-framework AppKit")
    endif()
    add_test(NAME canvas COMMAND tst_canvas)

    # The GPU renderer's cached drawing against a full redraw, on every
    # sample in testdata/ and the uncommitted samples/ (see --benchmark).
    file(GLOB TEST_SAMPLES ${REPO_ROOT}/testdata/*.art ${REPO_ROOT}/samples/*.art)
    foreach(sample ${TEST_SAMPLES})
        get_filename_component(name ${sample} NAME_WE)
        add_test(NAME benchmark_${name} COMMAND wascawy --benchmark ${sample} 800x600 3)
    endforeach()
endif()
