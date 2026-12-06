# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

cmake_minimum_required(VERSION 3.21)
project(pen_spike LANGUAGES CXX)
if(APPLE)
    enable_language(OBJCXX)
endif()

# QRhi (<rhi/qrhi.h>) is semi-public and needs GuiPrivate; that's deliberate.
set(QT_NO_PRIVATE_MODULE_WARNING ON)
find_package(Qt6 6.8 REQUIRED COMPONENTS Quick ShaderTools GuiPrivate)
qt_standard_project_setup(REQUIRES 6.8)

# ---- Rust core (crates/pen-core), built with cargo -------------------------
set(REPO_ROOT ${CMAKE_CURRENT_SOURCE_DIR}/../..)
set(PEN_CORE_LIB ${REPO_ROOT}/target/release/${CMAKE_STATIC_LIBRARY_PREFIX}pen_core${CMAKE_STATIC_LIBRARY_SUFFIX})
add_custom_target(pen_core_build
    COMMAND cargo build --release -p pen-core
    WORKING_DIRECTORY ${REPO_ROOT}
    BYPRODUCTS ${PEN_CORE_LIB}
    USES_TERMINAL)
add_library(pen_core STATIC IMPORTED)
set_target_properties(pen_core PROPERTIES
    IMPORTED_LOCATION ${PEN_CORE_LIB}
    INTERFACE_INCLUDE_DIRECTORIES ${REPO_ROOT}/crates/pen-core/include)

# ---- App --------------------------------------------------------------------
qt_add_executable(pen-spike MACOSX_BUNDLE main.cpp)
add_dependencies(pen-spike pen_core_build)

qt_add_qml_module(pen-spike
    URI PenSpike
    QML_FILES Main.qml
    SOURCES pencanvas.h pencanvas.cpp)

# Default GLSL targets include ES 1.00, which lacks fwidth(); skip it.
qt_add_shaders(pen-spike "shaders"
    PREFIX "/shaders"
    GLSL "330,300es"
    HLSL 50
    MSL 12
    FILES stamp.vert stamp.frag)

target_link_libraries(pen-spike PRIVATE Qt6::Quick Qt6::GuiPrivate pen_core)

# macOS: read pen pressure from native events (see macpen.h for why).
if(APPLE)
    target_sources(pen-spike PRIVATE macpen.h macpen.mm)
    target_link_libraries(pen-spike PRIVATE "-framework AppKit")
endif()
