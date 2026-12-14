file(STRINGS "${CMAKE_CURRENT_LIST_DIR}/wamr.lock" WAMR_PIN LIMIT_COUNT 1)
string(REGEX MATCH "^[0-9a-f]+" WAMR_REVISION "${WAMR_PIN}")
set(WAMR_ROOT_DIR "$ENV{MINTLEY_WAMR_CACHE}/${WAMR_REVISION}")
set(WAMR_COMPONENT "${WAMR_ROOT_DIR}/build-scripts/esp-idf/wamr/CMakeLists.txt")
if(NOT EXISTS "${WAMR_COMPONENT}")
    message(FATAL_ERROR "WAMR sources missing. Run firmware/tools/fetch-wamr.sh with bash.")
endif()

# The upstream ESP-IDF component handles platform setup and source selection.
# Mintley supplies the sandbox feature choices without Kconfig switches.
if (NOT CMAKE_BUILD_EARLY_EXPANSION)
    set(WAMR_BUILD_INSTRUCTION_METERING 1)
    set(WAMR_BUILD_ALLOC_WITH_USAGE 1)
    set(WAMR_BUILD_ALLOC_WITH_USER_DATA 1)
    set(WAMR_BUILD_JIT 0)
    set(WAMR_BUILD_FAST_JIT 0)
    set(WAMR_BUILD_LIBC_UVWASI 0)
    set(WAMR_BUILD_LIB_WASI_THREADS 0)
    set(WAMR_BUILD_THREAD_MGR 0)
    # Rust guests use memory.copy and memory.fill even without an allocator.
    # These are bounded by the same single-page memory as scalar accesses.
    set(WAMR_BUILD_BULK_MEMORY 1)
    set(WAMR_BUILD_REF_TYPES 0)
    set(WAMR_BUILD_SIMD 0)
    set(WAMR_BUILD_EXTENDED_CONST_EXPR 0)
    set(WAMR_DISABLE_HW_BOUND_CHECK 1)
endif()

include("${WAMR_COMPONENT}")
if (NOT CMAKE_BUILD_EARLY_EXPANSION)
    target_include_directories(${COMPONENT_LIB} PUBLIC "${WAMR_ROOT_DIR}/core/shared/mem-alloc")
endif()
