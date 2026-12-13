set(fastepd_src "$ENV{MINTLEY_FASTEPD_DIR}/src")
if(NOT EXISTS "${fastepd_src}/FastEPD.h")
    message(FATAL_ERROR "Missing pinned FastEPD. Run firmware/tools/fetch-stock.sh first.")
endif()

# The upstream C entry point is header-only. Compile exactly the same include
# list as bindgen, once, in the build tree. No Arduino core or C++ shim.
set(fastepd_unit "${CMAKE_CURRENT_BINARY_DIR}/fastepd.c")
set(fastepd_api "${CMAKE_CURRENT_BINARY_DIR}/api")
if(NOT CMAKE_BUILD_EARLY_EXPANSION)
    configure_file(include/mintley_fastepd.h "${fastepd_unit}" COPYONLY)
    # FastEPD::partialUpdate calls a file-local function in the C header.
    # Export just that symbol for bindgen, keeping the pinned source untouched.
    configure_file("${fastepd_src}/FastEPD.h" "${fastepd_api}/FastEPD.h" COPYONLY)
    file(READ "${fastepd_src}/FastEPD.inl" implementation)
    set(entry "int IRAM_ATTR bbepPartialUpdate(")
    string(REPLACE "static ${entry}" "${entry}" exported "${implementation}")
    if(exported STREQUAL implementation)
        message(FATAL_ERROR "FastEPD partial update signature changed. Review the binding.")
    endif()
    file(WRITE "${fastepd_api}/FastEPD.inl" "${exported}")
endif()
idf_component_register(SRCS "${fastepd_unit}"
                       INCLUDE_DIRS "${fastepd_api}" "${fastepd_src}"
                       REQUIRES driver esp_timer esp_lcd)

if(NOT CMAKE_BUILD_EARLY_EXPANSION)
    # This revision still uses Arduino spellings in an unrelated M5Paper
    # branch. Give the compiler and bindgen the same IDF equivalents.
    target_compile_definitions(${COMPONENT_LIB} PUBLIC
        pinMode=bbepPinMode digitalWrite=gpio_set_level)
    # This version sets only the original fields of IDF's I2C device
    # configuration. Keep newer optional flags and timing fields at zero.
    target_compile_options(${COMPONENT_LIB} PRIVATE -ftrivial-auto-var-init=zero)
endif()
