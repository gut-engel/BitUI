cmake_minimum_required(VERSION 3.25)
project(bitui-shell
    VERSION 0.1.0
    LANGUAGES CXX
)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

# Build type defaults
if(NOT CMAKE_BUILD_TYPE)
    set(CMAKE_BUILD_TYPE Release)
endif()

# Release optimizations
if(CMAKE_BUILD_TYPE STREQUAL "Release")
    set(CMAKE_CXX_FLAGS_RELEASE "${CMAKE_CXX_FLAGS_RELEASE} -O3 -flto=auto -fno-semantic-interposition")
    set(CMAKE_EXE_LINKER_FLAGS_RELEASE "${CMAKE_EXE_LINKER_FLAGS_RELEASE} -flto=auto -Wl,--strip-all,--as-needed,--gc-sections")
    set(CMAKE_SKIP_RPATH ON)
endif()

# Qt 6
find_package(Qt6 6.12 REQUIRED COMPONENTS
    Core
    Gui
    Qml
    Quick
    DBus
    WaylandClient
)

# LayerShellQt
find_package(LayerShellQt REQUIRED)

# Enable Qt features
set(CMAKE_AUTOMOC ON)
set(CMAKE_AUTORCC ON)

# Include directories
include_directories(${CMAKE_CURRENT_SOURCE_DIR}/src)

# QML resources
qt6_add_resources(bitui-shell_qml "qml.qrc")

# Main executable
add_executable(bitui-shell
    src/main.cpp
    src/compositorlink.cpp
    src/config.cpp
    src/panels.cpp
    src/system.cpp
    src/theme.cpp
    ${bitui-shell_qml}
)

target_link_libraries(bitui-shell PRIVATE
    Qt6::Core
    Qt6::Gui
    Qt6::Qml
    Qt6::Quick
    Qt6::DBus
    Qt6::WaylandClient
    LayerShellQt::Interface
)

# Install
install(TARGETS bitui-shell
    RUNTIME DESTINATION bin
)