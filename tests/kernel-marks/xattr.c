// Runs in the small Linux of test.sh: copies one xattr of a file to another, as root can.
// Usage: xattr FROM TO NAME NEW_NAME SKIP   (SKIP bytes at the start of the value are left out)
#include <stdio.h>
#include <stdlib.h>
#include <sys/xattr.h>

int main(int argc, char** argv) {
    static char value[65536];
    ssize_t len;
    int skip;

    if (argc != 6)
        return 2;

    skip = atoi(argv[5]);
    len = getxattr(argv[1], argv[3], value, sizeof(value));
    if (len < skip) {
        perror("getxattr");
        return 1;
    }

    if (setxattr(argv[2], argv[4], value + skip, len - skip, 0)) {
        perror("setxattr");
        return 1;
    }

    return 0;
}
