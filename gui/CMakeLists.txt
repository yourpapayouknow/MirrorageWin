cmake_minimum_required(VERSION 3.25)
project(MirrorageGUI VERSION 1.0.0 LANGUAGES C CXX)

if(NOT WIN32 OR NOT MSVC)
    message(FATAL_ERROR "MirrorageGUI requires Windows and MSVC.")
endif()

if(PROJECT_IS_TOP_LEVEL AND NOT DEFINED CMAKE_MSVC_RUNTIME_LIBRARY)
    set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
endif()

add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../vendor/iwmeiui" iwmeiui)
get_target_property(core_ui_source core-ui SOURCE_DIR)

add_library(mirrorage-gui-core STATIC
    src/diagnostics.cpp
    src/bcknd.cpp
    src/moon_discovery.cpp
    src/moon_settings.cpp
    src/moon_file_view.cpp
    src/about.cpp
    src/uiext.cpp
    src/app.cpp
)
# The shared control archive is used by the in-process configuration UI and by the
# Rust backend's lazy-loaded streaming module. No video/audio stack in the GUI.
add_library(mrg-moon-control STATIC src/moon_backend.cpp src/moon_control.cpp src/moon_identity.cpp src/cfg.cpp src/moon_wire.cpp)
target_sources(mrg-moon-control PRIVATE src/moon_usb.cpp src/moon_usb_local.cpp src/moon_usb_view.cpp)
target_link_libraries(mrg-moon-control PRIVATE setupapi)
target_sources(mrg-moon-control PRIVATE src/moon_file.cpp ../vendor/picohttpparser/picohttpparser.c)
target_include_directories(mrg-moon-control PRIVATE ../vendor/picohttpparser)
add_library(mirrorage-moon SHARED src/moon_bridge.cpp src/moon_diag.cpp src/moon_visual.cpp)
include("${CMAKE_CURRENT_SOURCE_DIR}/../windows/moonlight/native.cmake")
foreach(target mrg-moon-control mirrorage-moon)
    target_compile_features(${target} PUBLIC cxx_std_17)
    target_compile_options(${target} PRIVATE /utf-8 /W4)
    target_include_directories(${target} PRIVATE src include)
    target_link_libraries(${target} PRIVATE iwmeiui::iwmeiui)
endforeach()
target_link_libraries(mrg-moon-control PRIVATE mrg-ssl mrg-crypto crypt32 bcrypt winhttp websocket ws2_32 xmllite shlwapi windowsapp runtimeobject ole32 shell32 advapi32)
target_link_libraries(mirrorage-moon PRIVATE mrg-moon-control windowsapp d2d1 dwrite windowscodecs dwmapi)
target_link_libraries(mirrorage-gui-core PRIVATE mrg-moon-control windowsapp)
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
        version
        advapi32
        mrg-ssl mrg-crypto
        crypt32 runtimeobject
        winhttp
        dnsapi
        iphlpapi
        ws2_32
        xmllite
        shlwapi
        comctl32
        dxgi
        dwmapi
        shell32
        ole32
)

add_executable(mirrorage-gui WIN32 src/main.cpp resources/app.rc)
set_property(SOURCE resources/app.rc APPEND PROPERTY OBJECT_DEPENDS
    "${CMAKE_CURRENT_SOURCE_DIR}/resources/wallpaper-macos.jpg"
    "${CMAKE_CURRENT_SOURCE_DIR}/resources/wallpaper-windows.jpg"
    "${CMAKE_CURRENT_SOURCE_DIR}/resources/iwmei-avatar.jpg"
    "${CMAKE_CURRENT_SOURCE_DIR}/resources/legal/CN-terms.txt"
    "${CMAKE_CURRENT_SOURCE_DIR}/resources/legal/CN-privacy.txt"
    "${CMAKE_CURRENT_SOURCE_DIR}/resources/legal/INTL-terms.txt"
    "${CMAKE_CURRENT_SOURCE_DIR}/resources/legal/INTL-privacy.txt")
set_property(SOURCE resources/app.rc APPEND PROPERTY COMPILE_DEFINITIONS
    "MIRRORAGE_VERSION_NUM=${PROJECT_VERSION_MAJOR},${PROJECT_VERSION_MINOR},${PROJECT_VERSION_PATCH},0"
    "MIRRORAGE_VERSION_TEXT=\"${PROJECT_VERSION}\"")
target_compile_options(mirrorage-gui PRIVATE /utf-8 /W4)
target_link_libraries(mirrorage-gui PRIVATE mirrorage-gui-core)
add_dependencies(mirrorage-gui mirrorage-moon)

add_executable(mirrorage-gui-cli cli/main.cpp)
target_compile_options(mirrorage-gui-cli PRIVATE /utf-8 /W4)
target_link_libraries(mirrorage-gui-cli PRIVATE mirrorage-gui-core)

enable_testing()
add_executable(mirrorage-uninstall-cleanup-test src/uninstall_cleanup.cpp)
target_compile_features(mirrorage-uninstall-cleanup-test PRIVATE cxx_std_17)
target_compile_definitions(mirrorage-uninstall-cleanup-test PRIVATE MRG_CLEANUP_TEST UNICODE _UNICODE)
target_compile_options(mirrorage-uninstall-cleanup-test PRIVATE /utf-8 /W4)
target_link_libraries(mirrorage-uninstall-cleanup-test PRIVATE shell32 ole32 advapi32 uuid)
add_test(NAME mirrorage-uninstall-cleanup-offline COMMAND mirrorage-uninstall-cleanup-test)
add_executable(mirrorage-diagnostics-test tests/diagnostics_test.cpp)
target_link_libraries(mirrorage-diagnostics-test PRIVATE mirrorage-gui-core)
target_compile_options(mirrorage-diagnostics-test PRIVATE /utf-8 /W4)
add_test(NAME mirrorage-diagnostics-offline COMMAND mirrorage-diagnostics-test)
set_tests_properties(mirrorage-diagnostics-offline PROPERTIES TIMEOUT 180)
add_executable(mirrorage-moon-pointer-test tests/moon_pointer_test.cpp)
target_compile_features(mirrorage-moon-pointer-test PRIVATE cxx_std_17)
target_compile_definitions(mirrorage-moon-pointer-test PRIVATE WIN32_LEAN_AND_MEAN NOMINMAX)
target_include_directories(mirrorage-moon-pointer-test PRIVATE "${MRG_CORE}/src")
add_test(NAME mirrorage-moon-pointer-offline COMMAND mirrorage-moon-pointer-test)
add_executable(mirrorage-moon-usb-test tests/moon_usb_test.cpp)
target_include_directories(mirrorage-moon-usb-test PRIVATE src include)
target_compile_features(mirrorage-moon-usb-test PRIVATE cxx_std_17)
target_compile_options(mirrorage-moon-usb-test PRIVATE /utf-8)
target_link_libraries(mirrorage-moon-usb-test PRIVATE mrg-moon-control iwmeiui::iwmeiui mrg-ssl mrg-crypto ws2_32 windowsapp)
add_custom_command(TARGET mirrorage-moon-usb-test POST_BUILD COMMAND "${CMAKE_COMMAND}" -E copy_if_different
    "$<TARGET_FILE:mrg-ssl>" "$<TARGET_FILE:mrg-crypto>" "$<TARGET_FILE_DIR:mirrorage-moon-usb-test>" VERBATIM)
add_test(NAME mirrorage-moon-usb-offline COMMAND mirrorage-moon-usb-test)
set_tests_properties(mirrorage-moon-usb-offline PROPERTIES TIMEOUT 30)
add_executable(mirrorage-moon-tests tests/moon_backend.cpp)
target_compile_options(mirrorage-moon-tests PRIVATE /utf-8 /W4)
target_link_libraries(mirrorage-moon-tests PRIVATE mirrorage-gui-core)
add_test(NAME mirrorage-moon-backend COMMAND mirrorage-moon-tests)
add_test(NAME mirrorage-gui-smoke COMMAND mirrorage-gui --self-test)
add_test(NAME mirrorage-gui-cli-smoke COMMAND mirrorage-gui-cli --self-test)
add_executable(mirrorage-moon-discovery-test tests/moon_discovery_test.cpp)
target_link_libraries(mirrorage-moon-discovery-test PRIVATE mirrorage-gui-core)
add_test(NAME mirrorage-moon-discovery-offline COMMAND mirrorage-moon-discovery-test)
add_executable(mirrorage-moon-file-test tests/moon_file_transfer_test.cpp)
target_compile_options(mirrorage-moon-file-test PRIVATE /utf-8 /W4)
target_link_libraries(mirrorage-moon-file-test PRIVATE mirrorage-gui-core ole32)
add_test(NAME mirrorage-moon-file-offline COMMAND mirrorage-moon-file-test)


# Private test build independent of WiX/Inno, with an explicit portable manifest.
set(MRG_TEST_RUST "${CMAKE_CURRENT_SOURCE_DIR}/../target/release/mirrorage.exe" CACHE FILEPATH "Current Rust release for the native test package")
add_custom_target(native-test-package
    COMMAND "${CMAKE_COMMAND}" "-DSRC=${CMAKE_CURRENT_SOURCE_DIR}/.." "-DGUI=$<TARGET_FILE:mirrorage-gui>" "-DMODULE=$<TARGET_FILE:mirrorage-moon>" "-DGUI_CLI=$<TARGET_FILE:mirrorage-gui-cli>"
        "-DRUST=${MRG_TEST_RUST}" "-DBRIDGE=$<TARGET_FILE:mirrorage-nvdec-bridge>" "-DMEDIA=${MRG_MEDIA_RUNTIME_DIR}" "-DLIBS=${MRG_NATIVE_DEPS_DIR}"
        "-DDEST=${CMAKE_CURRENT_BINARY_DIR}/native-test-stage/$<CONFIG>" "-DZIP=${CMAKE_CURRENT_BINARY_DIR}/$<CONFIG>/Mirrorage-native-test.zip"
        -P "${CMAKE_CURRENT_SOURCE_DIR}/../windows/moonlight/test-package.cmake"
    DEPENDS mirrorage-gui mirrorage-gui-cli mirrorage-moon VERBATIM)

# Package the current GUI or an explicitly selected frozen release payload.
set(MIRRORAGE_RUNTIME_DIR "" CACHE PATH "Directory containing the two CLI executables and release license files")
set(MIRRORAGE_PREBUILT_GUI "" CACHE FILEPATH "Use a verified frozen GUI executable instead of compiling the application")
set(MIRRORAGE_INSTALLER_VERSION "${PROJECT_VERSION}" CACHE STRING "Windows installer release version")
if(MIRRORAGE_RUNTIME_DIR)
    if(NOT MSVC_CXX_ARCHITECTURE_ID STREQUAL "x64")
        message(FATAL_ERROR "The Mirrorage installers require x64 binaries.")
    endif()
    set(runtime_dir "${MRG_MEDIA_RUNTIME_DIR}")
    cmake_path(NORMAL_PATH runtime_dir)
    if(MIRRORAGE_PREBUILT_GUI)
        if(NOT EXISTS "${MIRRORAGE_PREBUILT_GUI}")
            message(FATAL_ERROR "Cannot find MIRRORAGE_PREBUILT_GUI.")
        endif()
        set(gui_exe "${MIRRORAGE_PREBUILT_GUI}")
        set(gui_dep "${MIRRORAGE_PREBUILT_GUI}" mirrorage-moon mirrorage-nvdec-bridge)
        set(gui_cli_exe "${MIRRORAGE_RUNTIME_DIR}/mirrorage-gui-cli.exe")
    else()
        execute_process(COMMAND "${MIRRORAGE_RUNTIME_DIR}/mirrorage.exe" --version
            RESULT_VARIABLE runtime_result
            OUTPUT_VARIABLE runtime_version
            OUTPUT_STRIP_TRAILING_WHITESPACE)
        if(NOT runtime_result STREQUAL "0" OR NOT runtime_version STREQUAL "mirrorage ${PROJECT_VERSION}")
            message(FATAL_ERROR "The MSI requires mirrorage.exe version ${PROJECT_VERSION}.")
        endif()
        set(gui_exe "$<TARGET_FILE:mirrorage-gui>")
        set(gui_dep mirrorage-gui mirrorage-gui-cli mirrorage-moon mirrorage-nvdec-bridge)
        set(gui_cli_exe "$<TARGET_FILE:mirrorage-gui-cli>")
    endif()

    execute_process(COMMAND "${MIRRORAGE_RUNTIME_DIR}/mirrorage.exe" --help
        RESULT_VARIABLE native_rc OUTPUT_VARIABLE native_help)
    if(NOT native_rc STREQUAL "0" OR NOT native_help MATCHES "--moon-session")
        message(FATAL_ERROR "The supplied Rust backend lacks native Sunshine; choose a matching current runtime.")
    endif()
    string(UUID installer_id NAMESPACE "580a1953-4d95-43e9-abfe-a5c6bf760582"
           NAME "Mirrorage Windows x64 ${MIRRORAGE_INSTALLER_VERSION}" TYPE SHA1 UPPER)
    set(installer_id "{${installer_id}}")
    set(msi_path "${CMAKE_CURRENT_BINARY_DIR}/$<CONFIG>/MirrorageWin.msi")
    add_executable(mirrorage-uninstall-cleanup WIN32 src/uninstall_cleanup.cpp)
    target_compile_features(mirrorage-uninstall-cleanup PRIVATE cxx_std_17)
    target_compile_definitions(mirrorage-uninstall-cleanup PRIVATE UNICODE _UNICODE)
    target_compile_options(mirrorage-uninstall-cleanup PRIVATE /utf-8 /W4)
    target_link_libraries(mirrorage-uninstall-cleanup PRIVATE shell32 ole32 advapi32 uuid)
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
    set(native_runtime opus.dll libcrypto-3-x64.dll libssl-3-x64.dll)
    set(native_files ${native_runtime})
    list(TRANSFORM native_files PREPEND "${MRG_NATIVE_DEPS_DIR}/")
    set(native_notices "${CMAKE_CURRENT_SOURCE_DIR}/../windows/moonlight")
    set(ziproot "${CMAKE_CURRENT_BINARY_DIR}/installer-payload")
    set(licenses LICENSE NOTICE.md GUI-LICENSE FFmpeg-LICENSE-LGPLv2.1 IronRDP-LICENSE-APACHE IronRDP-LICENSE-MIT)
    set(media avcodec-63.dll avutil-61.dll msvcp140.dll vcruntime140.dll vcruntime140_1.dll)
    set(license_paths ${licenses})
    set(media_paths ${media})
    list(TRANSFORM license_paths PREPEND "${MIRRORAGE_RUNTIME_DIR}/")
    list(TRANSFORM media_paths PREPEND "${runtime_dir}/")
    list(APPEND media_paths "$<TARGET_FILE:mirrorage-nvdec-bridge>")
    list(APPEND media mirrorage-nvdec-bridge.dll)
    add_custom_target(portable
        COMMAND "${CMAKE_COMMAND}" -E make_directory "${CMAKE_CURRENT_BINARY_DIR}/$<CONFIG>" "${ziproot}"
        COMMAND "${CMAKE_COMMAND}" -E copy_if_different "$<TARGET_FILE:mirrorage-moon>" "${ziproot}/mirrorage-moon.dll"
        COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${gui_exe}" "${ziproot}/mirrorage-gui.exe"
        COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${gui_cli_exe}" "${ziproot}/mirrorage-gui-cli.exe"
        COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${MIRRORAGE_RUNTIME_DIR}/mirrorage.exe" ${license_paths} ${media_paths} ${native_files} "${ziproot}"
        COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${native_notices}/THIRD-PARTY.txt" "${ziproot}/Moonlight-THIRD-PARTY.txt"
        COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${native_notices}/COPYING" "${ziproot}/Moonlight-COPYING"
        COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${native_notices}/SOURCES.txt" "${ziproot}/Moonlight-SOURCES.txt"
        COMMAND "${CMAKE_COMMAND}" -E touch "${ziproot}/mirrorage-portable.version"
        COMMAND "${CMAKE_COMMAND}" -E chdir "${ziproot}" "${CMAKE_COMMAND}" -E tar cf
            "${CMAKE_CURRENT_BINARY_DIR}/$<CONFIG>/MirrorageWin.zip" --format=zip --
            mirrorage-gui.exe mirrorage-gui-cli.exe mirrorage.exe mirrorage-moon.dll ${licenses} ${media} mirrorage-portable.version ${native_runtime} Moonlight-THIRD-PARTY.txt Moonlight-COPYING Moonlight-SOURCES.txt
        DEPENDS ${gui_dep}
        VERBATIM)
    add_custom_target(installer
        COMMAND "${WIX_EXECUTABLE}" build -arch x64 -ext "${WIX_UI_EXTENSION}"
            -intermediateFolder "${CMAKE_CURRENT_BINARY_DIR}/$<CONFIG>/wix"
            -pdbtype none
            -define "ProductVersion=${MIRRORAGE_INSTALLER_VERSION}"
            -define "ProductCode=${installer_id}"
            -define "CleanupExe=$<TARGET_FILE:mirrorage-uninstall-cleanup>"
            -define "GuiExe=${gui_exe}"
            -define "GuiCliExe=${gui_cli_exe}"
            -define "MoonBridge=$<TARGET_FILE:mirrorage-moon>"
            -define "NativeDepsDir=${MRG_NATIVE_DEPS_DIR}"
            -define "NativeNoticesDir=${native_notices}"
            -define "RuntimeDir=${MIRRORAGE_RUNTIME_DIR}"
            -define "MediaDir=${runtime_dir}"
            -define "MediaBridge=$<TARGET_FILE:mirrorage-nvdec-bridge>"
            -define "LicenseRtf=${license_rtf}"
            -define "AppIcon=${resources}/app.ico"
            -out "${msi_path}"
            "${resources}/installer.wxs"
        DEPENDS ${gui_dep} mirrorage-uninstall-cleanup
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
