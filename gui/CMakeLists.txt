cmake_minimum_required(VERSION 3.25)
project(MirrorageGUI VERSION 0.1.2 LANGUAGES CXX)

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
set_property(SOURCE resources/app.rc APPEND PROPERTY COMPILE_DEFINITIONS
    "MIRRORAGE_VERSION_NUM=${PROJECT_VERSION_MAJOR},${PROJECT_VERSION_MINOR},${PROJECT_VERSION_PATCH},0"
    "MIRRORAGE_VERSION_TEXT=\"${PROJECT_VERSION}\"")
target_compile_options(mirrorage-gui PRIVATE /utf-8 /W4)
target_link_libraries(mirrorage-gui PRIVATE mirrorage-gui-core)

add_executable(mirrorage-gui-cli cli/main.cpp)
target_compile_options(mirrorage-gui-cli PRIVATE /utf-8 /W4)
target_link_libraries(mirrorage-gui-cli PRIVATE mirrorage-gui-core)

enable_testing()
add_test(NAME mirrorage-gui-smoke COMMAND mirrorage-gui --self-test)
add_test(NAME mirrorage-gui-cli-smoke COMMAND mirrorage-gui-cli --self-test)

# 打包当前 GUI、同版本后端和许可；解码库仅来自本地固定目录。
set(MIRRORAGE_RUNTIME_DIR "" CACHE PATH "Directory containing mirrorage.exe and release license files")
if(MIRRORAGE_RUNTIME_DIR)
    if(NOT MSVC_CXX_ARCHITECTURE_ID STREQUAL "x64")
        message(FATAL_ERROR "The Mirrorage MSI requires an x64 GUI build.")
    endif()
    set(runtime_dir "${CMAKE_CURRENT_SOURCE_DIR}/../build/runtime-windows-x64")
    cmake_path(NORMAL_PATH runtime_dir)
    execute_process(COMMAND "${MIRRORAGE_RUNTIME_DIR}/mirrorage.exe" --version
        RESULT_VARIABLE runtime_result
        OUTPUT_VARIABLE runtime_version
        OUTPUT_STRIP_TRAILING_WHITESPACE)
    if(NOT runtime_result STREQUAL "0" OR NOT runtime_version STREQUAL "mirrorage ${PROJECT_VERSION}")
        message(FATAL_ERROR "The MSI requires mirrorage.exe version ${PROJECT_VERSION}.")
    endif()
    find_program(WIX_EXECUTABLE NAMES wix HINTS "$ENV{USERPROFILE}/.dotnet/tools" REQUIRED)
    add_custom_target(installer
        COMMAND "${WIX_EXECUTABLE}" build -arch x64
            -intermediateFolder "${CMAKE_CURRENT_BINARY_DIR}/$<CONFIG>/wix"
            -pdbtype none
            -define "ProductVersion=${PROJECT_VERSION}"
            -define "GuiExe=$<TARGET_FILE:mirrorage-gui>"
            -define "RuntimeDir=${MIRRORAGE_RUNTIME_DIR}"
            -define "MediaDir=${runtime_dir}"
            -define "AppIcon=${CMAKE_CURRENT_SOURCE_DIR}/resources/app.ico"
            -out "${CMAKE_CURRENT_BINARY_DIR}/$<CONFIG>/mirrorage-v${PROJECT_VERSION}-windows-x64.msi"
            "${CMAKE_CURRENT_SOURCE_DIR}/resources/installer.wxs"
        DEPENDS mirrorage-gui
        VERBATIM)
endif()
