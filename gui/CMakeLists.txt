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

# Package the current GUI or an explicitly selected frozen release payload.
set(MIRRORAGE_RUNTIME_DIR "" CACHE PATH "Directory containing the two CLI executables and release license files")
set(MIRRORAGE_PREBUILT_GUI "" CACHE FILEPATH "Use a verified frozen GUI executable instead of compiling the application")
set(MIRRORAGE_INSTALLER_VERSION "0.1.3" CACHE STRING "Windows installer release version")
if(MIRRORAGE_RUNTIME_DIR)
    if(NOT MSVC_CXX_ARCHITECTURE_ID STREQUAL "x64")
        message(FATAL_ERROR "The Mirrorage installers require x64 binaries.")
    endif()
    set(runtime_dir "${CMAKE_CURRENT_SOURCE_DIR}/../build/runtime-windows-x64")
    cmake_path(NORMAL_PATH runtime_dir)
    if(MIRRORAGE_PREBUILT_GUI)
        if(NOT EXISTS "${MIRRORAGE_PREBUILT_GUI}")
            message(FATAL_ERROR "Cannot find MIRRORAGE_PREBUILT_GUI.")
        endif()
        set(gui_exe "${MIRRORAGE_PREBUILT_GUI}")
        set(gui_dep "${MIRRORAGE_PREBUILT_GUI}")
    else()
        execute_process(COMMAND "${MIRRORAGE_RUNTIME_DIR}/mirrorage.exe" --version
            RESULT_VARIABLE runtime_result
            OUTPUT_VARIABLE runtime_version
            OUTPUT_STRIP_TRAILING_WHITESPACE)
        if(NOT runtime_result STREQUAL "0" OR NOT runtime_version STREQUAL "mirrorage ${PROJECT_VERSION}")
            message(FATAL_ERROR "The MSI requires mirrorage.exe version ${PROJECT_VERSION}.")
        endif()
        set(gui_exe "$<TARGET_FILE:mirrorage-gui>")
        set(gui_dep mirrorage-gui)
    endif()

    string(UUID installer_id NAMESPACE "580a1953-4d95-43e9-abfe-a5c6bf760582"
           NAME "Mirrorage Windows x64 ${MIRRORAGE_INSTALLER_VERSION}" TYPE SHA1 UPPER)
    set(installer_id "{${installer_id}}")
    set(msi_path "${CMAKE_CURRENT_BINARY_DIR}/$<CONFIG>/MirrorageWin.msi")
    set(resources "${CMAKE_CURRENT_SOURCE_DIR}/resources")
    find_program(WIX_EXECUTABLE NAMES wix HINTS "$ENV{USERPROFILE}/.dotnet/tools" REQUIRED)
    set(WIX_UI_EXTENSION "WixToolset.UI.wixext" CACHE STRING "WiX UI extension name or DLL matching wix.exe")

    file(READ "${CMAKE_CURRENT_SOURCE_DIR}/../LICENSE" license_text)
    string(ASCII 92 rtf_slash)
    string(REPLACE "${rtf_slash}" "${rtf_slash}${rtf_slash}" license_rtf_text "${license_text}")
    string(REPLACE "{" "${rtf_slash}{" license_rtf_text "${license_rtf_text}")
    string(REPLACE "}" "${rtf_slash}}" license_rtf_text "${license_rtf_text}")
    string(REPLACE "\r" "" license_rtf_text "${license_rtf_text}")
    string(REPLACE "\n" "${rtf_slash}par\n" license_rtf_text "${license_rtf_text}")
    set(license_rtf "${CMAKE_CURRENT_BINARY_DIR}/installer-license.rtf")
    file(WRITE "${license_rtf}" "{${rtf_slash}rtf1${rtf_slash}ansi{${rtf_slash}fonttbl{${rtf_slash}f0 Segoe UI;}}${rtf_slash}f0${rtf_slash}fs18\n${license_rtf_text}}")
    add_custom_target(installer
        COMMAND "${WIX_EXECUTABLE}" build -arch x64 -ext "${WIX_UI_EXTENSION}"
            -intermediateFolder "${CMAKE_CURRENT_BINARY_DIR}/$<CONFIG>/wix"
            -pdbtype none
            -define "ProductVersion=${MIRRORAGE_INSTALLER_VERSION}"
            -define "ProductCode=${installer_id}"
            -define "GuiExe=${gui_exe}"
            -define "RuntimeDir=${MIRRORAGE_RUNTIME_DIR}"
            -define "MediaDir=${runtime_dir}"
            -define "LicenseRtf=${license_rtf}"
            -define "AppIcon=${resources}/app.ico"
            -out "${msi_path}"
            "${resources}/installer.wxs"
        DEPENDS "${gui_dep}"
        VERBATIM)

    find_program(INNO_SETUP_COMPILER NAMES ISCC)
    if(INNO_SETUP_COMPILER)
        file(READ "${resources}/installer-zh-CN-LICENSE" translation_license)
        set(setup_license "${CMAKE_CURRENT_BINARY_DIR}/setup-license.txt")
        file(WRITE "${setup_license}" "${license_text}\n\n--- Inno Setup Chinese (Simplified) translation ---\n${translation_license}")
        add_custom_target(setup
            COMMAND "${INNO_SETUP_COMPILER}"
                "/DInstallerVersion=${MIRRORAGE_INSTALLER_VERSION}"
                "/DMsiProductCode=${installer_id}"
                "/DMsiFile=${msi_path}"
                "/DSetupLicense=${setup_license}"
                "/O${CMAKE_CURRENT_BINARY_DIR}/$<CONFIG>"
                "${resources}/installer.iss"
            DEPENDS installer
            VERBATIM)
    endif()
endif()
