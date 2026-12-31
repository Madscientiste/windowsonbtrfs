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

static subvol_owner made(const folder_owner& top, const folder_owner& windows, const folder_owner& normal) {
    system_owners system = { top, windows }, both = { normal, normal };
    return who_made(&system, &both);
}

int main() {
    const std::string NAME = "security.NTACL";
    const bytes bob = sid({ 21, 1, 2, 3, 1001 }), administrators = sid({ 32, 544 });
    const bytes installer = sid({ 80, 956008885, 3418522649, 1831038044, 1853292631, 2271478464 });
    const folder_owner windows = who(xattr(NAME, rights(installer))), user = who(xattr(NAME, rights(bob))), nobody = {};
    folder_owner owner;

    for (const bytes& ours : { sid({ 18 }), administrators, installer })
        for (const folder_owner& normal : { windows, user, nobody })
            expect("an owner of Windows itself counts", made(who(xattr(NAME, rights(ours))), windows, normal) == SUBVOL_OURS);
    expect("a user does not count", made(user, user, windows) == SUBVOL_OF_A_USER);
    expect("the owner of the normal Windows counts", made(user, user, user) == SUBVOL_OURS);
    owner = who(xattr(NAME, rights(sid({ 32, 545 }))));
    expect("nor does the group of all users", made(owner, owner, windows) == SUBVOL_OF_A_USER);

    expect("both folders count: the Windows folder", made(windows, user, windows) == SUBVOL_OF_A_USER);
    expect("both folders count: the top folder", made(user, windows, windows) == SUBVOL_OF_A_USER);
    expect("a user's folder counts more than an unknown one",
           made(nobody, user, windows) == SUBVOL_OF_A_USER && made(user, nobody, windows) == SUBVOL_OF_A_USER);
    expect("one unknown owner is enough for the warning",
           made(windows, nobody, windows) == SUBVOL_OWNER_UNKNOWN && made(nobody, windows, windows) == SUBVOL_OWNER_UNKNOWN);
    system_owners mixed = { windows, user }, normal = { windows, user };
    expect("a snapshot has the same two owners as the normal Windows", who_made(&mixed, &normal) == SUBVOL_OURS);
    mixed = { user, windows };
    expect("each folder has its own owner to be like", who_made(&mixed, &normal) == SUBVOL_OF_A_USER);
    expect("when the normal Windows has no known owner, a user's snapshot stays", made(user, user, nobody) == SUBVOL_OWNER_UNKNOWN);

    // Two names with one hash share an item.
    bytes two = xattr("user.other", rights(administrators)), second = xattr(NAME, rights(bob));
    two.insert(two.end(), second.begin(), second.end());
    owner = who(two);
    expect("the other name in the item does not count", made(owner, owner, windows) == SUBVOL_OF_A_USER);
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
    expect("root of Linux counts", made(root, root, windows) == SUBVOL_OURS && made(root, root, nobody) == SUBVOL_OURS);
    expect("a user of Linux does not", made(linux_user, linux_user, windows) == SUBVOL_OF_A_USER);
    expect("the same user of Linux counts", made(linux_user, linux_user, linux_user) == SUBVOL_OURS);
    return wrong != 0;
}
