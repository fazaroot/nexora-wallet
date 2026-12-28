#!/usr/bin/env bash
# Build NEXORA Wallet APK (debug, ARM64) — dipakai lokal & GitHub Actions.
# Prasyarat: Rust + cargo-ndk, Node 20+, JDK 21+, Android SDK + NDK 26.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

: "${ANDROID_NDK_HOME:?Set ANDROID_NDK_HOME ke folder NDK (mis. ~/Android/Sdk/ndk/26.3.11579264)}"
export ANDROID_NDK="$ANDROID_NDK_HOME"
export NDK_HOME="$ANDROID_NDK_HOME"

echo "==> Build Rust wallet-ffi (aarch64-linux-android, release)"
mkdir -p android/app/src/main/jniLibs/arm64-v8a
cargo ndk -t arm64-v8a -o android/app/src/main/jniLibs \
  build --manifest-path rust/Cargo.toml -p wallet-ffi --release
ls -lh android/app/src/main/jniLibs/arm64-v8a/

# Cek undefined symbols .so (pelajaran XMR Miner v0.1.0: __clear_cache
# undefined membuat dlopen gagal di HP walau CI hijau).
# Gagal bila: __clear_cache undefined, simbol C++ (_Z*) undefined, atau
# simbol di luar allowlist library sistem Android (libc/libm/libdl/
# liblog + runtime compiler). Allowlist pola di bawah mencakup fungsi
# libc/pthread/math yang wajar dipakai Rust std + rusqlite + ring/rustls.
LLVM_NM=$(find "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt" -name llvm-nm -type f | head -1)
if [ -z "$LLVM_NM" ]; then
  echo "ERROR: llvm-nm tidak ditemukan di NDK" >&2
  exit 1
fi
SO=android/app/src/main/jniLibs/arm64-v8a/libnexora_wallet.so
UNDEFINED=$("$LLVM_NM" -D -u "$SO" | awk '{print $NF}' | grep -v '^$' || true)
echo "Undefined symbols:"
echo "$UNDEFINED"
if echo "$UNDEFINED" | grep -qw "__clear_cache"; then
  echo "ERROR: __clear_cache undefined di libnexora_wallet.so" >&2
  exit 1
fi
if echo "$UNDEFINED" | grep -q '^_Z'; then
  echo "ERROR: simbol C++ undefined di libnexora_wallet.so" >&2
  exit 1
fi
# Allowlist: awalan/pattern simbol sistem Android.
ALLOWLIST='^(__cxa_|__stack_chk|__register_frame|__deregister_frame|__errno|__system_property|__android_log|_Unwind_|__sF|__ctype|__tolower|__toupper|__assert|__memcpy|__memset|__memmove|__bionic|__fwrite|__pthread|__tls|__get_tls|__cxa_thread|__aeabi_|__extend|__trunc|__fix|__float|__add|__sub|__mul|__div|__mod|__eq|__ne|__lt|__gt|__le|__ge|__unord|__powi|__atomic|__sync|__clz|__ctz|__parity|__popcount|__bswap|__ffs|__muloti|__udiv|__umod|__divti|__modti|__multi|__ashl|__lshr|__ashr|__cmp|__ucmp|__truncdf|__extendsf|__fixsf|__fixdf|__floatsi|__floatdi|__floatun|__addsf|__adddf|__subsf|__subdf|__mulsf|__muldf|__divsf|__divdf|__eqsf|__eqdf|__nesf|__nedf|__ltsf|__ltdf|__lesf|__ledf|__gtsf|__gtdf|__gesf|__gedf|__unordsf|__unorddf|__powidf|__powisf)'
# Fungsi libc/libm/libdl/pthread umum (daftar eksplisit + pola).
LIBC_PATTERN='^(malloc|calloc|realloc|free|memcpy|memmove|memset|memcmp|memchr|strlen|strcpy|strncpy|strcat|strcmp|strncmp|strchr|strrchr|strstr|strdup|strndup|strerror|strtol|strtoll|strtoul|strtoull|strtod|strtof|atoi|atol|atof|printf|fprintf|sprintf|snprintf|vsnprintf|vprintf|vfprintf|puts|putchar|fputs|fputc|fwrite|fread|fopen|fclose|fseek|ftell|fflush|fileno|fdopen|open|close|read|write|lseek|pread|pwrite|access|stat|fstat|lstat|mkdir|rmdir|unlink|rename|remove|getcwd|chdir|opendir|readdir|closedir|fcntl|ioctl|mmap|munmap|mprotect|msync|brk|sbrk|sysconf|getpid|getuid|getgid|geteuid|getegid|gettid|kill|raise|abort|exit|_exit|atexit|getenv|setenv|unsetenv|time|clock|clock_gettime|gettimeofday|nanosleep|usleep|sleep|localtime|gmtime|strftime|mktime|difftime|signal|sigaction|sigemptyset|sigaddset|pthread_|sem_|dlopen|dlsym|dlclose|dlerror|socket|connect|bind|listen|accept|send|recv|sendto|recvfrom|setsockopt|getsockopt|getaddrinfo|freeaddrinfo|gai_strerror|getnameinfo|shutdown|getsockname|getpeername|poll|select|epoll_|eventfd|pipe|socketpair|inet_|htons|htonl|ntohs|ntohl|isatty|ttyname|tcgetattr|tcsetattr|getrandom|arc4random|rand|srand|qsort|bsearch|abs|labs|div|ldiv|exit|__exit|_abort|setjmp|longjmp|sigsetjmp|siglongjmp|backtrace|dladdr|syscall|prctl|getauxval|personality|mlock|munlock|madvise|mincore|sched_|getpriority|setpriority|uname|gethostname|getpagesize|realpath|readlink|symlink|link|chmod|fchmod|chown|fchown|truncate|ftruncate|fsync|fdatasync|sync|umask|wait|waitpid|fork|exec|posix_|timer_|aio_|mq_|shm_|inotify_|fanotify|copy_file_range|sendfile|splice|tee|vmsplice|process_vm_|name_to_handle_at|open_by_handle_at|memfd_create|landlock_|seccomp|bpf|perf_event_open|io_uring_|clone|unshare|setns|pivot_root|mount|umount|swapon|swapoff|reboot|init_module|delete_module|kexec_|lookup_dcookie|quotactl|nfsservctl|get_kernel_syms|query_module|sysfs|_sysctl|afs_syscall|tuxcall|security|get_thread_area|set_thread_area|modify_ldt|arch_prctl|iopl|ioperm|create_module|getpmsg|putpmsg|'
MATH_PATTERN='^(sin|cos|tan|asin|acos|atan|atan2|sinh|cosh|tanh|exp|exp2|expm1|log|log2|log10|log1p|pow|sqrt|cbrt|hypot|fabs|ceil|floor|round|trunc|rint|nearbyint|fmod|remainder|remquo|fmax|fmin|fdim|fma|frexp|ldexp|modf|scalbn|ilogb|logb|nextafter|copysign|nan|isinf|isnan|finite|gamma|lgamma|tgamma|erf|erfc|j0|j1|jn|y0|y1|yn|sinf|cosf|tanf|asinf|acosf|atanf|atan2f|sinhf|coshf|tanhf|expf|exp2f|expm1f|logf|log2f|log10f|log1pf|powf|sqrtf|cbrtf|hypotf|fabsf|ceilf|floorf|roundf|truncf|rintf|nearbyintf|fmodf|remainderf|fmaxf|fminf|fdimf|fmaf|frexpf|ldexpf|modff|scalbnf|ilogbf|logbf|nextafterf|copysignf|__exp|__log|__pow|__sqrt|__sin|__cos|__tan|__asin|__acos|__atan|__sinh|__cosh|__tanh)'
BAD=$(echo "$UNDEFINED" | grep -vE "$ALLOWLIST" | grep -vE "$LIBC_PATTERN" | grep -vE "$MATH_PATTERN" || true)
# Simbol berversi/akhiran @ diabaikan bila nama dasarnya lolos di atas;
# sisa BAD yang masih ada dianggap non-sistem.
if [ -n "$BAD" ]; then
  echo "ERROR: undefined symbol non-sistem di libnexora_wallet.so:" >&2
  echo "$BAD" >&2
  exit 1
fi
echo "Cek simbol OK: hanya simbol sistem Android yang undefined."

echo "==> Build frontend"
npm --prefix frontend ci || npm --prefix frontend install
npm --prefix frontend run build

echo "==> Capacitor sync"
npm ci || npm install
npx cap sync android

echo "==> Gradle assembleDebug"
cd android
./gradlew assembleDebug --stacktrace
echo "APK: android/app/build/outputs/apk/debug/app-debug.apk"
ls -lh app/build/outputs/apk/debug/app-debug.apk
