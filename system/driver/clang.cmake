# Clang, with mingw's headers and libraries. GCC has no __try, so WinBtrfs built with it catches no kernel
# exception: a full disk or a bad address from a program then crashes Windows.
include(/src/mingw-amd64.cmake)
set(CMAKE_C_COMPILER clang)
set(CMAKE_CXX_COMPILER clang++)
set(CMAKE_C_COMPILER_TARGET x86_64-w64-mingw32)
set(CMAKE_CXX_COMPILER_TARGET x86_64-w64-mingw32)
# The same small helpers from mingw's headers end up in every file.
set(CMAKE_SHARED_LINKER_FLAGS_INIT -Wl,--allow-multiple-definition)
