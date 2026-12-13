if (NOT CMAKE_BUILD_EARLY_EXPANSION)
    file(STRINGS "${CMAKE_CURRENT_LIST_DIR}/breezybox.lock" BREEZYBOX_PIN LIMIT_COUNT 1)
    string(REGEX MATCH "^[0-9a-f]+" BREEZYBOX_REVISION "${BREEZYBOX_PIN}")
    set(BREEZYBOX "$ENV{MINTLEY_BREEZYBOX_CACHE}/${BREEZYBOX_REVISION}/src/components/breezybox")
    if (NOT EXISTS "${BREEZYBOX}/shell/sh.h")
        message(FATAL_ERROR "BreezyBox sources missing. Run firmware/tools/fetch-breezybox.sh with bash.")
    endif()
    set(breezy_sources
        "${BREEZYBOX}/shell/sh_arith.c"
        "${BREEZYBOX}/shell/sh_builtins.c"
        "${BREEZYBOX}/shell/sh_exec.c"
        "${BREEZYBOX}/shell/sh_expand.c"
        "${BREEZYBOX}/shell/sh_glob.c"
        "${BREEZYBOX}/shell/sh_lex.c"
        "${BREEZYBOX}/shell/sh_parse.c"
        "${BREEZYBOX}/shell/sh_redir.c"
        "${BREEZYBOX}/shell/sh_state.c"
        "${BREEZYBOX}/cmd/cat.c"
        "${BREEZYBOX}/cmd/cp.c"
        "${BREEZYBOX}/cmd/head.c"
        "${BREEZYBOX}/cmd/ls.c"
        "${BREEZYBOX}/cmd/mkdir.c"
        "${BREEZYBOX}/cmd/mv.c"
        "${BREEZYBOX}/cmd/printf.c"
        "${BREEZYBOX}/cmd/rm.c"
        "${BREEZYBOX}/cmd/tail.c"
        "${BREEZYBOX}/cmd/wc.c"
    )
    set(breezy_includes "${BREEZYBOX}/shell" "${BREEZYBOX}/include")
    # Apply the same names to the SDK declarations and BreezyBox calls.
    # Other ESP-IDF components keep their normal filesystem and environment APIs.
    foreach(function fopen stat opendir mkdir remove rmdir rename access getenv setenv unsetenv)
        set_property(SOURCE ${breezy_sources} APPEND PROPERTY COMPILE_DEFINITIONS
            "${function}=mintley_shell_${function}")
    endforeach()
    set(redir_callers ${breezy_sources})
    list(REMOVE_ITEM redir_callers "${BREEZYBOX}/shell/sh_redir.c")
    set_property(SOURCE ${redir_callers} APPEND PROPERTY COMPILE_DEFINITIONS
        "sh_redir_apply=mintley_shell_redir_apply")
endif()

idf_component_register(
    SRCS ${breezy_sources}
    INCLUDE_DIRS "include" ${breezy_includes}
    REQUIRES console
)
