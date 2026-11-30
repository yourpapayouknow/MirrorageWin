# The vendored Core UI tree already includes the native-only patch.
set(UI_CORE_STATIC ON)
set(UI_CORE_NATIVE_ONLY ON)
set(UI_CORE_BUILD_INTERNAL_TESTS OFF)
set(core_ui_dir "${CMAKE_CURRENT_SOURCE_DIR}/../core-ui")
add_subdirectory("${core_ui_dir}" core-ui EXCLUDE_FROM_ALL)

add_library(iwmeiui STATIC src/iwmeiui.cpp)
add_library(iwmeiui::iwmeiui ALIAS iwmeiui)
target_compile_features(iwmeiui PUBLIC cxx_std_17)
target_compile_options(iwmeiui PRIVATE /utf-8)
target_include_directories(iwmeiui PUBLIC include PRIVATE src "${core_ui_dir}/src/ui")
target_link_libraries(iwmeiui PUBLIC core-ui)
