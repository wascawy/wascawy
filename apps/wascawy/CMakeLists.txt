# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

cmake_minimum_required(VERSION 3.22)
# The app version people see (About, the bundles, the stores, package
# names). For a release: raise it, add a <release> to
# io.github.wascawy.Wascawy.metainfo.xml (a test checks they agree), and
# tag the commit vX.Y.Z.
project(wascawy VERSION 0.2.0 LANGUAGES CXX)
# The build number: the stores need it to go up with every upload (Android's
# versionCode, Apple's CFBundleVersion, Windows' fourth version part). It's
# the number of commits along main's line (first-parent), so a commit gets
# the same number wherever it's built and main's only go up. Without git
# history (a source archive, the Flatpak, a shallow clone gives 1) it's 0
# unless WASCAWY_BUILD_NUMBER is set.
set(WASCAWY_BUILD_NUMBER "" CACHE STRING "Build number (default: commits on the first-parent line)")
set(BUILD_NUMBER "${WASCAWY_BUILD_NUMBER}")
if(BUILD_NUMBER STREQUAL "")
    set(BUILD_NUMBER 0)
    # Android's and iOS's toolchains search only their sysroot; git is
    # the host's.
    find_program(WASCAWY_GIT git NO_CMAKE_FIND_ROOT_PATH)
    if(WASCAWY_GIT)
        execute_process(COMMAND "${WASCAWY_GIT}" rev-list --count --first-parent HEAD
            WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}"
            OUTPUT_VARIABLE _count RESULT_VARIABLE _result
            OUTPUT_STRIP_TRAILING_WHITESPACE ERROR_QUIET)
        if(_result EQUAL 0 AND _count MATCHES "^[0-9]+$")
            set(BUILD_NUMBER ${_count})
            # Configure again when HEAD moves (a commit, checkout or pull),
            # so the number follows.
            execute_process(COMMAND "${WASCAWY_GIT}" rev-parse --path-format=absolute
                    --git-path HEAD --git-path logs/HEAD
                WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}"
                OUTPUT_VARIABLE _git_files OUTPUT_STRIP_TRAILING_WHITESPACE ERROR_QUIET)
            string(REPLACE "\n" ";" _git_files "${_git_files}")
            foreach(_file IN LISTS _git_files)
                if(EXISTS "${_file}")
                    set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${_file}")
                endif()
            endforeach()
        endif()
    endif()
endif()
if(NOT BUILD_NUMBER MATCHES "^[0-9]+$" OR BUILD_NUMBER GREATER 65535)
    message(FATAL_ERROR "WASCAWY_BUILD_NUMBER must be 0-65535 (Windows' limit), not '${BUILD_NUMBER}'")
endif()
message(STATUS "Wascawy ${PROJECT_VERSION}, build ${BUILD_NUMBER}")

# APPLE covers iOS too; MACOS is the Mac only.
if(APPLE AND NOT IOS)
    set(MACOS ON)
endif()
if(MACOS)
    enable_language(OBJCXX)
endif()

# QRhi (<rhi/qrhi.h>) is semi-public and needs GuiPrivate; that's deliberate.
set(QT_NO_PRIVATE_MODULE_WARNING ON)
find_package(Qt6 6.8 REQUIRED COMPONENTS Quick QuickControls2 ShaderTools GuiPrivate LinguistTools)
# The UI's strings are US English; translations are in i18n/ (see
# "Translations" below).
qt_standard_project_setup(REQUIRES 6.8
    I18N_SOURCE_LANGUAGE en
    I18N_TRANSLATED_LANGUAGES en_AU)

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
set(CANVAS_SOURCES penpad.h penpad.cpp pressurecurve.h pressurecurve.cpp doccanvas.h doccanvas_p.h doccanvas.cpp doccanvasrenderer.cpp doccanvas_files.cpp doccanvas_input.cpp
    doccanvas_layers.cpp doccanvas_selection.cpp doccanvas_thumbnails.cpp scenerenderer.h scenerenderer.cpp thumbnails.h thumbnails.cpp exportimage.h exportimage.cpp
    fileopener.h fileopener.cpp viewglide.h)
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

# The copyright line macOS's Get Info and Windows Explorer show.
set(WASCAWY_COPYRIGHT "Copyright © 2026 Wascawy contributors. MPL-2.0.")

# The icon: macOS bundle icon, Windows resource, PNGs for Qt's window icon.
# Regenerate them from icons/wascawy.svg with icons/make-icons.sh.
set(APP_ICON_SOURCES)
if(MACOS)
    set(APP_ICON_SOURCES icons/wascawy.icns)
    set_source_files_properties(icons/wascawy.icns PROPERTIES MACOSX_PACKAGE_LOCATION Resources)
elseif(WIN32)
    # The icon and the version Explorer shows, from wascawy.rc.in.
    configure_file(wascawy.rc.in ${CMAKE_CURRENT_BINARY_DIR}/wascawy.rc @ONLY)
    set(APP_ICON_SOURCES ${CMAKE_CURRENT_BINARY_DIR}/wascawy.rc)
endif()

set(PLATFORM_SOURCES)
if(ANDROID)
    set(PLATFORM_SOURCES androidback.h androidback.cpp)
endif()

# ---- Licences ---------------------------------------------------------------
# LICENCES.txt: Wascawy's licence and those of Qt, its third-party parts and
# the Rust crates (packaging/licences.py). Built into the app for Help >
# Licences, and beside it in every download. Release builds set
# WASCAWY_REQUIRE_QT_SBOM, so a Qt without SBOMs (Homebrew's) can't make
# one that lists too little.
option(WASCAWY_REQUIRE_QT_SBOM "Fail if Qt's SBOMs (<Qt prefix>/sbom) are missing" OFF)
# The host's Python, also when cross-compiling.
find_program(WASCAWY_PYTHON NAMES python3 python NO_CMAKE_FIND_ROOT_PATH REQUIRED)
set(LICENCES_FILE ${CMAKE_CURRENT_BINARY_DIR}/LICENCES.txt)
set(_licences_args)
if(EXISTS "${QT6_INSTALL_PREFIX}/sbom")
    list(APPEND _licences_args --qt-sbom-dir "${QT6_INSTALL_PREFIX}/sbom")
endif()
if(WASCAWY_REQUIRE_QT_SBOM)
    list(APPEND _licences_args --require-qt-sbom)
endif()
file(GLOB _licence_texts CONFIGURE_DEPENDS ${REPO_ROOT}/packaging/licences/*.txt)
add_custom_command(OUTPUT ${LICENCES_FILE}
    COMMAND ${WASCAWY_PYTHON} ${REPO_ROOT}/packaging/licences.py --out ${LICENCES_FILE}
        --app-version ${PROJECT_VERSION} --qt-version ${Qt6_VERSION}
        --cargo ${Rust_CARGO_CACHED} --rust-target ${Rust_CARGO_TARGET_CACHED} ${_licences_args}
    DEPENDS ${REPO_ROOT}/packaging/licences.py ${_licence_texts} ${REPO_ROOT}/Cargo.lock ${REPO_ROOT}/LICENSE
        ${REPO_ROOT}/crates/art-format/NOTICE.md ${CMAKE_CURRENT_SOURCE_DIR}/fonts/LICENSE-Roboto.txt
    COMMENT "Writing LICENCES.txt"
    VERBATIM)
set(LICENCES_SOURCES)
if(MACOS)
    # A copy in the bundle's Resources too, readable without the app.
    set(LICENCES_SOURCES ${LICENCES_FILE})
    set_source_files_properties(${LICENCES_FILE} PROPERTIES MACOSX_PACKAGE_LOCATION Resources)
endif()

qt_add_executable(wascawy MACOSX_BUNDLE main.cpp ${APP_ICON_SOURCES} ${PLATFORM_SOURCES} ${LICENCES_SOURCES})

qt_add_qml_module(wascawy
    URI Wascawy
    QML_FILES Main.qml Panels.qml KPanel.qml KIcon.qml KButton.qml KSlider.qml KRangeSlider.qml KField.qml
        ToolStrip.qml BrushPanel.qml ColorPanel.qml LayersPanel.qml ShortcutSheet.qml LicenceSheet.qml ExportDialog.qml
        PreferencesDialog.qml PressureCurveEditor.qml PressureTestPad.qml KTextButton.qml theme.js icons.js presets.js palettes.js panels.js numbers.js
    SOURCES ${CANVAS_SOURCES} brushpreview.h brushpreview.cpp devreload.h devreload.cpp licences.h
        translations.h translations.cpp)
qt_add_resources(wascawy "licences" PREFIX "/" BASE ${CMAKE_CURRENT_BINARY_DIR} FILES ${LICENCES_FILE})

# Roboto, the typeface Mischief uses (Apache 2.0, from googlefonts/roboto-2).
qt_add_resources(wascawy "fonts" PREFIX "/" FILES fonts/Roboto-Regular.ttf)
qt_add_resources(wascawy "icons" PREFIX "/" FILES
    icons/png/wascawy-16.png icons/png/wascawy-32.png icons/png/wascawy-48.png icons/png/wascawy-64.png
    icons/png/wascawy-128.png icons/png/wascawy-256.png icons/png/wascawy-512.png)

wascawy_add_shaders(wascawy)

# ---- Translations -----------------------------------------------------------
# i18n/wascawy_<lang>.ts, one per language in qt_standard_project_setup
# above, built into the app as :/i18n/wascawy_<lang>.qm (translations.cpp
# loads them). wascawy_en.ts holds only the English plural forms of
# strings with %n. After changing the UI's strings, collect them with
#   cmake --build target/wascawy-build --target update_translations
# (CI fails when that would change a .ts file). The .ts files leave out
# line numbers, so they change only when strings do.
# Only the sources: not what the build generates (LICENCES.txt, Qt's
# generated C++).
set_property(TARGET wascawy APPEND PROPERTY QT_EXCLUDE_SOURCES_FROM_TRANSLATION "${CMAKE_CURRENT_BINARY_DIR}/*")
qt_add_translations(TARGETS wascawy
    TS_FILE_DIR i18n
    PLURALS_TS_FILE i18n/wascawy_en.ts
    RESOURCE_PREFIX /i18n
    LUPDATE_OPTIONS -locations none)

target_link_libraries(wascawy PRIVATE Qt6::Quick Qt6::QuickControls2 Qt6::GuiPrivate wy_bridge)
target_compile_definitions(wascawy PRIVATE WASCAWY_VERSION="${PROJECT_VERSION}" WASCAWY_BUILD=${BUILD_NUMBER})
set_target_properties(wascawy PROPERTIES
    MACOSX_BUNDLE_BUNDLE_NAME Wascawy
    MACOSX_BUNDLE_GUI_IDENTIFIER io.github.wascawy.Wascawy
    MACOSX_BUNDLE_SHORT_VERSION_STRING ${PROJECT_VERSION}
    MACOSX_BUNDLE_BUNDLE_VERSION ${BUILD_NUMBER}
    MACOSX_BUNDLE_COPYRIGHT "${WASCAWY_COPYRIGHT}")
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
        XCODE_ATTRIBUTE_ASSETCATALOG_COMPILER_APPICON_NAME AppIcon
        # Debug info in the dSYM (ios-build.sh copies it into the archive),
        # for crash reports with function names and lines: CMake's Release
        # flags have no -g. The archive strips the app, so it's no bigger.
        XCODE_ATTRIBUTE_GCC_GENERATE_DEBUGGING_SYMBOLS YES
        XCODE_ATTRIBUTE_DEBUG_INFORMATION_FORMAT dwarf-with-dsym)
    # The privacy manifest: Qt's stay in its static frameworks.
    target_sources(wascawy PRIVATE ios/Assets.xcassets ios/PrivacyInfo.xcprivacy)
    set_source_files_properties(ios/Assets.xcassets ios/PrivacyInfo.xcprivacy
        PROPERTIES MACOSX_PACKAGE_LOCATION Resources)
endif()

# macOS: pen pressure for pen input that arrives as mouse events (Sidecar).
if(MACOS)
    target_link_libraries(wascawy PRIVATE "-framework AppKit")
endif()

# Android: the package name is the app ID.
if(ANDROID)
    set(_android_version_code ${BUILD_NUMBER})
    if(_android_version_code LESS 1)
        set(_android_version_code 1)
    endif()
    set_target_properties(wascawy PROPERTIES
        QT_ANDROID_PACKAGE_NAME io.github.wascawy.Wascawy
        QT_ANDROID_APP_NAME Wascawy
        QT_ANDROID_VERSION_NAME ${PROJECT_VERSION}
        # Android needs 1 or more.
        QT_ANDROID_VERSION_CODE ${_android_version_code}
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
    # Where Flatpak (and distributions) keep an app's licences.
    install(FILES ${LICENCES_FILE} DESTINATION ${CMAKE_INSTALL_DATADIR}/licenses/io.github.wascawy.Wascawy)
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
    # QML tests (tests/qml/tst_*.qml): the app's QML, copied beside
    # stand-ins for its C++ types (tests/qml/stubs), run with both kinds of
    # tab focus: macOS's default (text fields and lists) and all controls.
    find_package(Qt6 REQUIRED COMPONENTS QuickTest)
    set(QML_TEST_DIR ${CMAKE_CURRENT_BINARY_DIR}/qmltest)
    foreach(f PreferencesDialog.qml PressureCurveEditor.qml PressureTestPad.qml KTextButton.qml theme.js numbers.js)
        configure_file(${f} ${QML_TEST_DIR}/qml/${f} COPYONLY)
    endforeach()
    foreach(f PressureCurve.qml PenPad.qml qmldir)
        configure_file(tests/qml/stubs/${f} ${QML_TEST_DIR}/qml/${f} COPYONLY)
    endforeach()
    file(GLOB QML_TESTS CONFIGURE_DEPENDS ${CMAKE_CURRENT_SOURCE_DIR}/tests/qml/tst_*.qml)
    foreach(f ${QML_TESTS})
        get_filename_component(name ${f} NAME)
        configure_file(${f} ${QML_TEST_DIR}/tests/${name} COPYONLY)
    endforeach()
    qt_add_executable(tst_qml tests/qml/tst_qml.cpp)
    target_compile_definitions(tst_qml PRIVATE QUICK_TEST_SOURCE_DIR="${QML_TEST_DIR}/tests")
    target_link_libraries(tst_qml PRIVATE Qt6::QuickTest Qt6::Gui)
    add_test(NAME qml_tab_text_and_lists COMMAND tst_qml)
    set_tests_properties(qml_tab_text_and_lists PROPERTIES ENVIRONMENT WASCAWY_TAB_FOCUS=text)
    add_test(NAME qml_tab_all_controls COMMAND tst_qml)
    set_tests_properties(qml_tab_all_controls PROPERTIES ENVIRONMENT WASCAWY_TAB_FOCUS=all)
    # The AppStream metadata's newest release is this version.
    add_test(NAME metainfo_version COMMAND ${CMAKE_COMMAND}
        -DVERSION=${PROJECT_VERSION}
        -DMETAINFO=${CMAKE_CURRENT_SOURCE_DIR}/io.github.wascawy.Wascawy.metainfo.xml
        -P ${CMAKE_CURRENT_SOURCE_DIR}/tests/check-metainfo-version.cmake)
    # macOS puts About, Preferences and Quit in the application menu by
    # their text, in every language, and nothing else.
    file(GLOB _ts_files CONFIGURE_DEPENDS ${CMAKE_CURRENT_SOURCE_DIR}/i18n/*.ts)
    add_test(NAME menu_roles COMMAND ${WASCAWY_PYTHON} -I ${CMAKE_CURRENT_SOURCE_DIR}/tests/check-menu-roles.py
        ${CMAKE_CURRENT_SOURCE_DIR}/Main.qml ${_ts_files})
    # The macOS and iOS Info.plists declare the .art file type alike.
    add_test(NAME plist_art_type COMMAND ${WASCAWY_PYTHON} -I ${CMAKE_CURRENT_SOURCE_DIR}/tests/check-plist-art-type.py
        ${CMAKE_CURRENT_SOURCE_DIR}/Info.plist.in ${CMAKE_CURRENT_SOURCE_DIR}/ios/Info.plist.in)

    # The GPU renderer's cached drawing against a full redraw, on every
    # sample in testdata/ and the uncommitted samples/ (see --benchmark).
    file(GLOB TEST_SAMPLES ${REPO_ROOT}/testdata/*.art ${REPO_ROOT}/samples/*.art)
    foreach(sample ${TEST_SAMPLES})
        get_filename_component(name ${sample} NAME_WE)
        add_test(NAME benchmark_${name} COMMAND wascawy --benchmark ${sample} 800x600 3)
    endforeach()
endif()
