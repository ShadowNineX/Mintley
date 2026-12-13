set(SOURCES "")
set(WOLF_INCLUDES ".")

if(NOT CMAKE_BUILD_EARLY_EXPANSION)
    file(STRINGS "${CMAKE_CURRENT_LIST_DIR}/ssh.lock" PINS)
    foreach(PIN IN LISTS PINS)
        string(REGEX MATCH "^(wolfssh|wolfssl) ([0-9a-f]+) " PIN_FIELDS "${PIN}")
        set(${CMAKE_MATCH_1}_ROOT "$ENV{MINTLEY_SSH_CACHE}/${CMAKE_MATCH_1}-${CMAKE_MATCH_2}")
    endforeach()
    if(NOT EXISTS "${wolfssh_ROOT}/src/ssh.c" OR NOT EXISTS "${wolfssl_ROOT}/wolfcrypt/src/wc_port.c")
        message(FATAL_ERROR "wolfSSH/wolfSSL sources missing. Run firmware/tools/fetch-ssh.sh with bash.")
    endif()
    list(APPEND WOLF_INCLUDES "${wolfssh_ROOT}" "${wolfssl_ROOT}")
    foreach(FILE internal io log ossh port ssh wolfsftp wolfterm)
        list(APPEND SOURCES "${wolfssh_ROOT}/src/${FILE}.c")
    endforeach()
    # Apply the same virtual paths as BreezyBox only to the upstream SFTP
    # server. Never remap native ESP-IDF or wolfCrypt file operations.
    foreach(function stat opendir mkdir remove rmdir rename)
        set_property(SOURCE "${wolfssh_ROOT}/src/wolfsftp.c" APPEND PROPERTY COMPILE_DEFINITIONS
            "${function}=mintley_shell_${function}")
    endforeach()
    foreach(function open chmod truncate)
        set_property(SOURCE "${wolfssh_ROOT}/src/wolfsftp.c" APPEND PROPERTY COMPILE_DEFINITIONS
            "${function}=mintley_sftp_${function}")
    endforeach()
    set_property(SOURCE "${wolfssh_ROOT}/src/port.c" APPEND PROPERTY COMPILE_DEFINITIONS
        "fopen=mintley_shell_fopen")
    foreach(FILE aes asn coding curve25519 ecc ed25519 error fe_low_mem fe_operations
                 ge_low_mem ge_operations hash hmac kdf logging memory random sha sha256
                 sha512 signature sp_c32 sp_int wc_port wolfmath)
        list(APPEND SOURCES "${wolfssl_ROOT}/wolfcrypt/src/${FILE}.c")
    endforeach()
endif()

idf_component_register(
    SRCS ${SOURCES}
    INCLUDE_DIRS "include" ${WOLF_INCLUDES}
    PRIV_REQUIRES esp_hw_support esp_timer freertos lwip pthread
)
target_compile_definitions(${COMPONENT_LIB} PRIVATE WOLFSSL_USER_SETTINGS)
