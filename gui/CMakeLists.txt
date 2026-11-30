cmake_minimum_required(VERSION 3.25)
project(MirrorageGUI LANGUAGES CXX)

if(NOT WIN32 OR NOT MSVC)
    message(FATAL_ERROR "MirrorageGUI requires Windows and MSVC.")
endif()

if(PROJECT_IS_TOP_LEVEL AND NOT DEFINED CMAKE_MSVC_RUNTIME_LIBRARY)
    set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
endif()

add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../vendor/iwmeiui" iwmeiui)
get_target_property(core_ui_source core-ui SOURCE_DIR)

add_library(mirrorage-gui-core STATIC
    src/cfg.cpp
    src/bcknd.cpp
    src/uiext.cpp
    src/app.cpp
)
target_compile_features(mirrorage-gui-core PUBLIC cxx_std_17)
target_compile_options(mirrorage-gui-core PRIVATE /utf-8 /W4)
target_include_directories(mirrorage-gui-core
    PUBLIC
        "${CMAKE_CURRENT_SOURCE_DIR}/include"
        "${CMAKE_CURRENT_SOURCE_DIR}/src"
    PRIVATE
        "${core_ui_source}/src/ui"
)
target_link_libraries(mirrorage-gui-core
    PUBLIC
        iwmeiui::iwmeiui
    PRIVATE
        advapi32
        comctl32
        dxgi
        dwmapi
        shell32
        ole32
)

add_executable(mirrorage-gui WIN32 src/main.cpp resources/app.rc)
set_property(SOURCE resources/app.rc APPEND PROPERTY OBJECT_DEPENDS
    "${CMAKE_CURRENT_SOURCE_DIR}/resources/wallpaper-macos.jpg"
    "${CMAKE_CURRENT_SOURCE_DIR}/resources/wallpaper-windows.jpg")
target_compile_options(mirrorage-gui PRIVATE /utf-8 /W4)
target_link_libraries(mirrorage-gui PRIVATE mirrorage-gui-core)

add_executable(mirrorage-gui-cli cli/main.cpp)
target_compile_options(mirrorage-gui-cli PRIVATE /utf-8 /W4)
target_link_libraries(mirrorage-gui-cli PRIVATE mirrorage-gui-core)

enable_testing()
add_test(NAME mirrorage-gui-smoke COMMAND mirrorage-gui --self-test)
add_test(NAME mirrorage-gui-cli-smoke COMMAND mirrorage-gui-cli --self-test)
