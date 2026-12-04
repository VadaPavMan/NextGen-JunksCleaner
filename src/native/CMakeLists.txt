add_library(junkscleaner_native SHARED
    core/version.cpp
    core/status.cpp
    core/snapshot.cpp
    core/path_safety.cpp
    core/cleanup_engine.cpp
    core/cleanup_api.cpp
    core/memory_cleaner.cpp
    core/uninstaller_api.cpp
)

target_include_directories(junkscleaner_native
    PUBLIC
        $<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/include>
        $<INSTALL_INTERFACE:include>
    PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}
)

target_compile_definitions(junkscleaner_native
    PRIVATE
        JC_BUILD_SHARED
)

if(WIN32)
    target_sources(junkscleaner_native PRIVATE
        platform/windows/platform_windows.cpp
        platform/windows/platform_monitor_windows.cpp
        platform/windows/platform_memory_windows.cpp
        platform/windows/platform_uninstaller_windows.cpp
        platform/windows/platform_uninstaller_win_extra.cpp
        platform/windows/platform_uninstaller_win_appx.c
    )
    target_link_libraries(junkscleaner_native PRIVATE ntdll psapi advapi32 ole32 shell32 uuid gdi32 user32)
    if(MINGW)
        target_link_options(junkscleaner_native PRIVATE -static-libgcc -static-libstdc++)
    endif()
elseif(UNIX AND NOT APPLE)
    target_sources(junkscleaner_native PRIVATE
        platform/linux/platform_linux.cpp
        platform/linux/platform_monitor_linux.cpp
        platform/linux/platform_memory_linux.cpp
        platform/linux/platform_uninstaller_linux.cpp
    )
endif()

set_target_properties(junkscleaner_native PROPERTIES
    VERSION ${PROJECT_VERSION}
    SOVERSION ${PROJECT_VERSION_MAJOR}
    OUTPUT_NAME "junkscleaner_native"
)

if(WIN32)
    add_executable(jc_mem_helper WIN32
        helper/jc_mem_helper.cpp
        helper/jc_mem_helper.rc
        platform/windows/platform_memory_windows.cpp
    )
    target_include_directories(jc_mem_helper PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/include
        ${CMAKE_CURRENT_SOURCE_DIR}
    )
    target_link_libraries(jc_mem_helper PRIVATE ntdll psapi advapi32 user32 shell32 kernel32)
    if(MSVC)
        target_link_options(jc_mem_helper PRIVATE /MANIFEST:NO)
    elseif(MINGW)
        target_link_options(jc_mem_helper PRIVATE -static-libgcc -static-libstdc++)
    endif()
endif()
