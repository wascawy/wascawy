cmake_minimum_required(VERSION 3.22)
project(kurrawong LANGUAGES CXX)
if(APPLE)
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
corrosion_import_crate(MANIFEST_PATH ${REPO_ROOT}/Cargo.toml CRATES kurrawong-ffi)
corrosion_add_cxxbridge(kw_bridge CRATE kurrawong_ffi FILES lib.rs)

# ---- App --------------------------------------------------------------------
qt_add_executable(kurrawong MACOSX_BUNDLE main.cpp)

qt_add_qml_module(kurrawong
    URI Kurrawong
    QML_FILES Main.qml Panels.qml KPanel.qml KIcon.qml KButton.qml KSlider.qml KRangeSlider.qml KField.qml
        ToolStrip.qml BrushPanel.qml ColorPanel.qml LayersPanel.qml
        theme.js icons.js presets.js
    SOURCES doccanvas.h doccanvas.cpp scenerenderer.h scenerenderer.cpp brushpreview.h brushpreview.cpp thumbnails.h thumbnails.cpp
        devreload.h devreload.cpp)

# Roboto, the typeface Mischief uses (Apache 2.0, from googlefonts/roboto-2).
qt_add_resources(kurrawong "fonts" PREFIX "/" FILES fonts/Roboto-Regular.ttf)

qt_add_shaders(kurrawong "shaders"
    PREFIX "/shaders"
    BASE shaders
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

target_link_libraries(kurrawong PRIVATE Qt6::Quick Qt6::QuickControls2 Qt6::GuiPrivate kw_bridge)

# macOS: pen pressure for pen input that arrives as mouse events (Sidecar).
if(APPLE)
    target_sources(kurrawong PRIVATE macpen.h macpen.mm)
    target_link_libraries(kurrawong PRIVATE "-framework AppKit")
endif()
