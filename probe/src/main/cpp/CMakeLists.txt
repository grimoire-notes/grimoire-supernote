cmake_minimum_required(VERSION 3.22.1)
project(grimprobe C)
set(FE ${CMAKE_CURRENT_SOURCE_DIR}/../../../../third_party/fasteink/core)
add_library(grimprobe SHARED probe_jni.c ${FE}/src/fasteink.c ${FE}/src/ebc_driver.c ${FE}/src/rotate.c)
target_include_directories(grimprobe PRIVATE ${FE}/include)
target_compile_options(grimprobe PRIVATE -O2 -Wall -Wextra -Werror)
target_link_libraries(grimprobe jnigraphics log)

# The process probe's child: a native program, named like a library so the package installer
# unpacks it into the app's library folder, the one place an app may start a program from.
add_executable(probechild probe_child.c ${FE}/src/fasteink.c ${FE}/src/ebc_driver.c ${FE}/src/rotate.c)
target_include_directories(probechild PRIVATE ${FE}/include)
target_compile_options(probechild PRIVATE -O2 -Wall -Wextra -Werror)
set_target_properties(probechild PROPERTIES OUTPUT_NAME "libprobechild.so"
    RUNTIME_OUTPUT_DIRECTORY ${CMAKE_LIBRARY_OUTPUT_DIRECTORY})
