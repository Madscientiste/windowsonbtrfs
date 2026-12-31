// Who made a subvolume: what the loader's btrfs part reads from the disk. A user can choose most of these bytes.
#include <stdint.h>
#include <stdio.h>
#include <string>
#include <vector>
#include "btrfs/owner.h"

using bytes = std::vector<uint8_t>;
static int wrong;

static void expect(const char* what, bool ok) {
    if (!ok) {
        printf("wrong: %s\n", what);
        wrong++;
    }
}

static void add(bytes& to, uint32_t n, int size) {
    for (int i = 0; i < size; i++)
        to.push_back(n >> (8 * i));
}

static bytes sid(std::vector<uint32_t> numbers) {
    bytes out = { 1, (uint8_t)numbers.size(), 0, 0, 0, 0, 0, 5 };
    for (uint32_t n : numbers)
        add(out, n, 4);
    return out;
}

static bytes rights(const bytes& owner, uint32_t at = 20) {
    bytes out = { 1, 0, 4, 0x80 };
    add(out, at, 4);
    out.resize(20);
    out.insert(out.end(), owner.begin(), owner.end());
    return out;
}

static bytes xattr(std::string name, const bytes& value) {
    bytes out(25);
    add(out, value.size(), 2);
    add(out, name.size(), 2);
    out.push_back(8);
    out.insert(out.end(), name.begin(), name.end());
    out.insert(out.end(), value.begin(), value.end());
    return out;
}

// Each item gets memory of exactly its own size, so that the compiler's checks see a read past its end.
static bool read(const bytes& item, folder_owner& owner) {
    bytes exact(item.begin(), item.end());
    exact.shrink_to_fit();
    owner = {};
    return owner_from_xattrs(exact.data(), exact.size(), &owner);
}

static folder_owner who(const bytes& item) {
    folder_owner owner;
    read(item, owner);
    return owner;
}

int main() {
    const std::string NAME = "security.NTACL";
    const bytes bob = sid({ 21, 1, 2, 3, 1001 }), administrators = sid({ 32, 544 });
    const bytes installer = sid({ 80, 956008885, 3418522649, 1831038044, 1853292631, 2271478464 });
    folder_owner owner, windows = who(xattr(NAME, rights(installer))), nobody = {};

    for (const bytes& ours : { sid({ 18 }), administrators, installer })
        expect("an owner of Windows itself counts", owner_is_ours(&(owner = who(xattr(NAME, rights(ours)))), &windows));
    owner = who(xattr(NAME, rights(bob)));
    expect("a user is known, and does not count", owner.known && !owner_is_ours(&owner, &windows));
    expect("the owner of C:\\ counts", owner_is_ours(&owner, &owner));
    expect("nor does the group of all users", !owner_is_ours(&(owner = who(xattr(NAME, rights(sid({ 32, 545 }))))), &windows));

    // Two names with one hash share an item.
    bytes two = xattr("user.other", rights(administrators)), second = xattr(NAME, rights(bob));
    two.insert(two.end(), second.begin(), second.end());
    owner = who(two);
    expect("the other name in the item does not count", owner.known && !owner_is_ours(&owner, &windows));
    expect("without our name, there are no rights", !read(xattr("user.other", rights(administrators)), owner));

    const bytes good = xattr(NAME, rights(administrators));
    for (size_t size = 0; size < good.size(); size++)
        expect("a cut item has no owner", !who(bytes(good.begin(), good.begin() + size)).known);
    for (uint32_t at : { 0u, 19u, 29u, 36u, 37u, 0x7fffffffu, 0xffffffffu, 0xfffffff8u })
        expect("an owner at a wrong place", !who(xattr(NAME, rights(administrators, at))).known);
    for (uint8_t count : { 3, 15, 16, 255 }) {
        bytes long_one = administrators;
        long_one[1] = count;
        expect("an owner that is longer than its item", !who(xattr(NAME, rights(long_one))).known);
    }
    expect("the longest owner fits", who(xattr(NAME, rights(sid(std::vector<uint32_t>(15, 7))))).sid_size == MAX_SID_SIZE);
    expect("one more does not", !who(xattr(NAME, rights(sid(std::vector<uint32_t>(16, 7))))).known);

    folder_owner root = { .known = true, .uid = 0 }, linux_user = { .known = true, .uid = 1000 };
    expect("root of Linux counts", owner_is_ours(&root, &windows));
    expect("a user of Linux does not", !owner_is_ours(&linux_user, &windows) && !owner_is_ours(&linux_user, &nobody));
    expect("an unknown owner does not", !owner_is_ours(&nobody, &nobody));
    return wrong != 0;
}
