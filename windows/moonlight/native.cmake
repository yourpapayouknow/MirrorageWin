# Only the GameStream protocol and the two native codec/crypto libraries are
# needed. Nothing from Qt, the V+ executable or its plugin tree is loaded.
enable_language(C)
include(FetchContent)
set(MRG_COMMON_SOURCE "" CACHE PATH "Offline checkout of qiin2333/moonlight-common-c at the pinned revision (including submodules)")
set(MRG_WINDOWS_DEPS "" CACHE PATH "Offline extracted moonlight-qt-deps v19 windows-x64 SDK")
if(NOT MRG_COMMON_SOURCE)
  FetchContent_Declare(mrg_common_src GIT_REPOSITORY https://github.com/qiin2333/moonlight-common-c.git
    GIT_TAG 39e442e1f30c5687bab370f82f9f908063c8113f GIT_SUBMODULES enet nanors GIT_SUBMODULES_RECURSE ON
    SOURCE_SUBDIR unused)
  FetchContent_MakeAvailable(mrg_common_src)
  set(MRG_COMMON_SOURCE "${mrg_common_src_SOURCE_DIR}")
endif()
if(NOT MRG_WINDOWS_DEPS)
  FetchContent_Declare(mrg_win_sdk URL https://github.com/moonlight-stream/moonlight-qt-deps/releases/download/v19/Windows-x64.zip
    URL_HASH SHA256=65ff1bd439222e1e2750054f960dcd6fac46190027da16db7403e345c295f10f SOURCE_SUBDIR unused)
  FetchContent_MakeAvailable(mrg_win_sdk)
  set(MRG_WINDOWS_DEPS "${mrg_win_sdk_SOURCE_DIR}")
endif()
set(MRG_NATIVE_DEPS_DIR "${MRG_WINDOWS_DEPS}/lib/x64")
set(MRG_CORE "${MRG_COMMON_SOURCE}")
file(GLOB mrg_core_files CONFIGURE_DEPENDS "${MRG_CORE}/src/*.c")
add_library(mrg-gamestream STATIC ${mrg_core_files}
  "${MRG_CORE}/nanors/rs.c" "${MRG_CORE}/nanors/deps/obl/oblas_common.c" "${MRG_CORE}/nanors/deps/obl/oblas_lite.c")
foreach(f callbacks compress host list packet peer protocol win32)
  target_sources(mrg-gamestream PRIVATE "${MRG_CORE}/enet/${f}.c")
endforeach()
target_include_directories(mrg-gamestream PUBLIC "${MRG_CORE}/src" PRIVATE "${MRG_CORE}/enet/include" "${MRG_CORE}/nanors" "${MRG_CORE}/nanors/deps" "${MRG_CORE}/nanors/deps/obl")
target_compile_definitions(mrg-gamestream PRIVATE HAS_SOCKLEN_T=1 HAS_QOS_FLOWID=1 HAS_PQOS_FLOWID=1 NDEBUG)
target_compile_options(mrg-gamestream PRIVATE /std:c11 /experimental:c11atomics /utf-8)
foreach(lib ssl crypto opus)
  if(lib STREQUAL "opus")
    set(stem opus)
    set(dll opus.dll)
  else()
    set(stem "lib${lib}")
    set(dll "lib${lib}-3-x64.dll")
  endif()
  add_library("mrg-${lib}" SHARED IMPORTED)
  set_target_properties("mrg-${lib}" PROPERTIES IMPORTED_IMPLIB "${MRG_NATIVE_DEPS_DIR}/${stem}.lib"
    IMPORTED_LOCATION "${MRG_NATIVE_DEPS_DIR}/${dll}" INTERFACE_INCLUDE_DIRECTORIES "${MRG_WINDOWS_DEPS}/include;${MRG_WINDOWS_DEPS}/include/x64")
endforeach()
target_link_libraries(mrg-gamestream PRIVATE mrg-crypto ws2_32 winmm iphlpapi qwave)
set(MRG_FFMPEG_INCLUDE_DIR "${CMAKE_CURRENT_LIST_DIR}/../../build/v012release/f/sdk/mirrorage-ffmpeg/include" CACHE PATH "Headers matching the Mirrorage FFmpeg runtime")
if(NOT EXISTS "${MRG_FFMPEG_INCLUDE_DIR}/libavcodec/avcodec.h")
  message(FATAL_ERROR "Set MRG_FFMPEG_INCLUDE_DIR to the matching Mirrorage FFmpeg SDK include directory")
endif()
target_include_directories(mirrorage-moon BEFORE PRIVATE "${MRG_FFMPEG_INCLUDE_DIR}")
# Only pinned API declarations for optional dynamic PyroWave loading; no runtime.
target_include_directories(mirrorage-moon BEFORE PRIVATE "${CMAKE_CURRENT_LIST_DIR}/../../vendor")
target_sources(mirrorage-moon PRIVATE src/moon_stream.cpp src/moon_abr.cpp src/moon_io.cpp src/moon_softvideo.cpp)
target_link_libraries(mirrorage-moon PRIVATE mrg-gamestream mrg-opus hid xaudio2 xinput ole32 oleaut32 runtimeobject windowscodecs windowsapp shell32 bcrypt gdi32)
# All sibling GUI/CLI/test executables share a config-specific target directory.
add_custom_command(TARGET mirrorage-moon POST_BUILD COMMAND "${CMAKE_COMMAND}" -E copy_if_different
  "$<TARGET_FILE:mrg-opus>" "$<TARGET_FILE:mrg-crypto>" "$<TARGET_FILE:mrg-ssl>" "$<TARGET_FILE_DIR:mirrorage-moon>" VERBATIM)
# Build the native rendering ABI from this checkout. A copied bridge from an older
# Apple-only package can load successfully but lacks current Moonlight entry points.
set(mrg_nvdec "${CMAKE_CURRENT_LIST_DIR}/../nvdec")
get_filename_component(mrg_ffmpeg_sdk "${MRG_FFMPEG_INCLUDE_DIR}" DIRECTORY)
foreach(component avcodec avutil)
  find_library(MRG_FFMPEG_${component}_IMPLIB NAMES "${component}" HINTS "${mrg_ffmpeg_sdk}/lib" "${mrg_ffmpeg_sdk}/bin" NO_DEFAULT_PATH REQUIRED)
endforeach()
add_library(mirrorage-nvdec-bridge SHARED
  "${mrg_nvdec}/decoder.cpp" "${mrg_nvdec}/present.cpp" "${mrg_nvdec}/render.cpp" "${mrg_nvdec}/bridge.cpp")
target_compile_features(mirrorage-nvdec-bridge PRIVATE cxx_std_17)
target_compile_options(mirrorage-nvdec-bridge PRIVATE /utf-8 /W4 /permissive-)
target_include_directories(mirrorage-nvdec-bridge SYSTEM PRIVATE "${MRG_FFMPEG_INCLUDE_DIR}")
set_property(TARGET mirrorage-nvdec-bridge PROPERTY MSVC_RUNTIME_LIBRARY "MultiThreadedDLL")
target_link_libraries(mirrorage-nvdec-bridge PRIVATE "${MRG_FFMPEG_avcodec_IMPLIB}" "${MRG_FFMPEG_avutil_IMPLIB}" d3d11 dxgi d3dcompiler dxguid user32)
add_dependencies(mirrorage-moon mirrorage-nvdec-bridge)
set(MRG_MEDIA_RUNTIME_DIR "${CMAKE_CURRENT_LIST_DIR}/../../build/runtime-windows-x64" CACHE PATH "Mirrorage FFmpeg DLLs and Visual C++ runtime files")
add_custom_command(TARGET mirrorage-moon POST_BUILD COMMAND "${CMAKE_COMMAND}" -E copy_if_different
  "${MRG_MEDIA_RUNTIME_DIR}/avcodec-63.dll" "${MRG_MEDIA_RUNTIME_DIR}/avutil-61.dll" "$<TARGET_FILE_DIR:mirrorage-moon>" VERBATIM)
