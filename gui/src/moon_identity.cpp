// Sunshine GameStream identity. Private keys at rest use current-user DPAPI.
#include "head.h"
#include "mrg_locale.h"
#include "moon_identity.h"
#include <dpapi.h>
#include <openssl/buffer.h>
#include <openssl/pem.h>
#include <openssl/rand.h>
#include <openssl/rsa.h>
#include <cctype>
#include <iterator>
namespace mrg::moon {
namespace fs = std::filesystem;
namespace {
void good(int rc) { require(rc > 0, tr(L"无法完成本机身份的加密操作",L"Unable to encrypt local identity")); }
Bytes bioData(BIO *b) {
    BUF_MEM *m = nullptr;
    BIO_get_mem_ptr(b, &m);
    require(m != nullptr, tr(L"无法读取证书",L"Cannot read certificate"));
    return {m->data, m->length};
}
Bytes pem(X509 *x) {
    Bio b(BIO_new(BIO_s_mem()));
    require(!!b, tr(L"内存不足",L"Out of memory"));
    good(PEM_write_bio_X509(b.get(), x));
    return bioData(b.get());
}
Key parseKey(const Bytes &s) {
    Bio b(BIO_new_mem_buf(s.data(), int(s.size())));
    return Key(b ? PEM_read_bio_PrivateKey(b.get(), nullptr, nullptr, nullptr) : nullptr);
}
Bytes file(const fs::path &p, size_t limit) {
    std::error_code ec;
    if (!fs::exists(p, ec)) {
        require(!ec, tr(L"无法检查配对文件",L"Cannot inspect pairing file"));
        return {};
    }
    auto sz = fs::file_size(p, ec);
    require(!ec && sz > 0 && sz <= limit, tr(L"配对文件长度无效",L"Invalid pairing file size"));
    std::ifstream in(p, std::ios::binary);
    Bytes s(size_t(sz), '\0');
    require(bool(in.read(s.data(), s.size())), tr(L"无法读取配对文件",L"Cannot read pairing file"));
    return s;
}
Bytes protect(const Bytes &s, bool enc) {
    DATA_BLOB src{DWORD(s.size()), (BYTE *)s.data()}, dst{};
    BOOL ok = enc ? CryptProtectData(&src, L"Mirrorage Sunshine identity", nullptr, nullptr, nullptr,
                                     CRYPTPROTECT_UI_FORBIDDEN, &dst)
                  : CryptUnprotectData(&src, nullptr, nullptr, nullptr, nullptr, CRYPTPROTECT_UI_FORBIDDEN, &dst);
    require(!!ok, tr(L"Windows 无法读取或保护当前账户的配对身份",L"Windows cannot read or protect this account's pairing identity"));
    Bytes out((char *)dst.pbData, dst.cbData);
    SecureZeroMemory(dst.pbData, dst.cbData);
    LocalFree(dst.pbData);
    return out;
}
Bytes unwrap(Bytes s) {
    if (s.size() >= 2 && s.front() == '"' && s.back() == '"')
        s = s.substr(1, s.size() - 2);
    if (s.size() < 12 || s.compare(0, 11, "@ByteArray(") != 0 || s.back() != ')')
        return s;
    Bytes v;
    for (size_t i = 11; i + 1 < s.size(); ++i) {
        char c = s[i];
        if (c != '\\') {
            v += c;
            continue;
        }
        if (++i + 1 >= s.size())
            return {};
        c = s[i];
        if (c == 'n')
            v += '\n';
        else if (c == 'r')
            v += '\r';
        else if (c == 't')
            v += '\t';
        else if (c == '\\' || c == '"')
            v += c;
        else
            return {};
    }
    return v;
}
fs::path localAppData() {
    wchar_t loc[32768]{};
    auto n = GetEnvironmentVariableW(L"LOCALAPPDATA", loc, 32768);
    require(n && n < 32768 && fs::path(loc).is_absolute(), tr(L"无法找到本机应用数据目录",L"Cannot locate local app data directory"));
    return loc;
}
using Map = std::map<Bytes, Bytes>;
Map legacy(bool secrets) {
    auto s = file(localAppData() / L"Mirrorage/Engines/MoonlightVPlus/Moonlight Game Streaming Project/Moonlight.ini",
                  2 * 1024 * 1024);
    Map m;
    Bytes section, line;
    std::istringstream in(s);
    while (std::getline(in, line)) {
        if (!line.empty() && line.back() == '\r')
            line.pop_back();
        if (line.empty())
            continue;
        if (line.front() == '[') {
            section = line;
            continue;
        }
        auto p = line.find('=');
        if (p == line.npos)
            continue;
        Bytes key = line.substr(0, p);
        if ((secrets && section == "[General]" && (key == "certificate" || key == "key" || key == "uniqueid")) ||
            (!secrets && section == "[hosts]" && (key.find("\\uuid") != key.npos || key.find("\\srvcert") != key.npos)))
            m[key] = unwrap(line.substr(p + 1));
    }
    OPENSSL_cleanse(s.data(), s.size());
    return m;
}
Cert generateCertificate(EVP_PKEY *key) {
    Cert x(X509_new());
    require(bool(x), tr(L"内存不足",L"Out of memory"));
    good(X509_set_version(x.get(), 2));
    auto serial = random(8);
    serial[0] &= 0x7f;
    uint64_t sn = 0;
    for (unsigned char c : serial)
        sn = sn * 256 + c;
    good(ASN1_INTEGER_set_uint64(X509_get_serialNumber(x.get()), sn ? sn : 1));
    require(X509_gmtime_adj(X509_getm_notBefore(x.get()), -3600) &&
                X509_gmtime_adj(X509_getm_notAfter(x.get()), 60L * 60 * 24 * 365 * 20),
            tr(L"证书有效期无效",L"Invalid certificate validity period"));
    good(X509_set_pubkey(x.get(), key));
    auto name = X509_get_subject_name(x.get());
    good(X509_NAME_add_entry_by_txt(name, "CN", MBSTRING_ASC, (const unsigned char *)"Mirrorage GameStream Client", -1,
                                    -1, 0));
    good(X509_set_issuer_name(x.get(), name));
    good(X509_sign(x.get(), key, EVP_sha256()));
    return x;
}
std::filesystem::path pinPath(const Bytes &id) {
    require(!id.empty() && id.size() <= 256, tr(L"主机身份无效",L"Invalid host identity"));
    return privateRoot() / L"hosts" / (hex(digest(id)) + ".pem");
}
} // namespace
fs::path privateRoot() { return localAppData() / L"Mirrorage" / L"Sunshine"; }
Bytes random(size_t n) {
    Bytes s(n, '\0');
    good(RAND_bytes((unsigned char *)s.data(), int(n)));
    return s;
}
Bytes hex(const Bytes &s) {
    constexpr char tbl[] = "0123456789abcdef";
    Bytes r;
    r.reserve(s.size() * 2);
    for (unsigned char v : s) {
        r += tbl[v >> 4];
        r += tbl[v & 15];
    }
    return r;
}
Bytes unhex(const Bytes &s) {
    require(s.size() % 2 == 0, tr(L"主机返回了无效编码",L"Host returned invalid encoding"));
    auto nib = [](char c) {
        return c >= '0' && c <= '9'   ? c - '0'
               : c >= 'a' && c <= 'f' ? c - 'a' + 10
               : c >= 'A' && c <= 'F' ? c - 'A' + 10
                                      : -1;
    };
    Bytes r;
    for (size_t i = 0; i < s.size(); i += 2) {
        int a = nib(s[i]), b = nib(s[i + 1]);
        require(a >= 0 && b >= 0, tr(L"主机返回了无效编码",L"Host returned invalid encoding"));
        r += char(a * 16 + b);
    }
    return r;
}
Bytes digest(const Bytes &s) {
    unsigned char out[EVP_MAX_MD_SIZE];
    unsigned n = 0;
    good(EVP_Digest(s.data(), s.size(), out, &n, EVP_sha256(), nullptr));
    return {(char *)out, n};
}
Bytes aes(const Bytes &s, const Bytes &k, bool enc) {
    require(k.size() == 16 && !s.empty() && s.size() % 16 == 0 && s.size() < 65536, tr(L"配对挑战长度无效",L"Invalid pairing challenge length"));
    Ptr<EVP_CIPHER_CTX, EVP_CIPHER_CTX_free> ctx(EVP_CIPHER_CTX_new());
    require(bool(ctx), tr(L"内存不足",L"Out of memory"));
    good(EVP_CipherInit_ex(ctx.get(), EVP_aes_128_ecb(), nullptr, (const unsigned char *)k.data(), nullptr, enc));
    good(EVP_CIPHER_CTX_set_padding(ctx.get(), 0));
    Bytes out(s.size() + 16, '\0');
    int n = 0, tail = 0;
    good(EVP_CipherUpdate(ctx.get(), (unsigned char *)out.data(), &n, (const unsigned char *)s.data(), int(s.size())));
    good(EVP_CipherFinal_ex(ctx.get(), (unsigned char *)out.data() + n, &tail));
    out.resize(n + tail);
    return out;
}
Cert parseCert(const Bytes &s) {
    Bio b(BIO_new_mem_buf(s.data(), int(s.size())));
    return Cert(b ? PEM_read_bio_X509(b.get(), nullptr, nullptr, nullptr) : nullptr);
}
Bytes certSignature(X509 *x) {
    const ASN1_BIT_STRING *sig = nullptr;
    X509_get0_signature(&sig, nullptr, x);
    require(sig && sig->length > 0, tr(L"证书缺少签名",L"Certificate missing signature"));
    return {(char *)sig->data, size_t(sig->length)};
}
Bytes sign(EVP_PKEY *k, const Bytes &s) {
    Ptr<EVP_MD_CTX, EVP_MD_CTX_free> c(EVP_MD_CTX_new());
    require(!!c, tr(L"内存不足",L"Out of memory"));
    good(EVP_DigestSignInit(c.get(), nullptr, EVP_sha256(), nullptr, k));
    size_t n = 0;
    good(EVP_DigestSign(c.get(), nullptr, &n, (unsigned char *)s.data(), s.size()));
    Bytes out(n, '\0');
    good(EVP_DigestSign(c.get(), (unsigned char *)out.data(), &n, (unsigned char *)s.data(), s.size()));
    out.resize(n);
    return out;
}
bool verify(X509 *x, const Bytes &s, const Bytes &signature) {
    Ptr<EVP_MD_CTX, EVP_MD_CTX_free> c(EVP_MD_CTX_new());
    return c && EVP_DigestVerifyInit(c.get(), nullptr, EVP_sha256(), nullptr, X509_get0_pubkey(x)) > 0 &&
           EVP_DigestVerify(c.get(), (unsigned char *)signature.data(), signature.size(), (unsigned char *)s.data(),
                            s.size()) == 1;
}
void atomicWrite(const fs::path &path, const Bytes &s) {
    std::error_code ec;
    fs::create_directories(path.parent_path(), ec);
    require(!ec, tr(L"无法创建本机配对目录",L"Cannot create local pairing directory"));
    auto tmp = path;
    tmp += L"." + utftow(hex(random(8))) + L".tmp";
    {
        std::ofstream f(tmp, std::ios::binary | std::ios::trunc);
        f.write(s.data(), s.size());
        f.close();
        if (!f) {
            fs::remove(tmp, ec);
            throw Issue(tr(L"无法写入本机配对数据",L"Cannot write local pairing data"));
        }
    }
    if (!MoveFileExW(tmp.c_str(), path.c_str(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
        fs::remove(tmp, ec);
        throw Issue(tr(L"配对数据保存失败",L"Failed to save pairing data"));
    }
}
std::shared_ptr<const Identity> identity() {
    // Cross-process locks ensure a CLI and GUI cannot each publish a different new identity.
    auto root = privateRoot();
    std::error_code ec;
    fs::create_directories(root, ec);
    require(!ec, tr(L"无法建立配对目录",L"Cannot create pairing directory"));
    struct Lock {
        HANDLE h = INVALID_HANDLE_VALUE;
        ~Lock() {
            if (h != INVALID_HANDLE_VALUE)
                CloseHandle(h);
        }
    } lock;
    for (int i = 0; i < 100; ++i) {
        lock.h = CreateFileW((root / L"identity.lock").c_str(), GENERIC_READ | GENERIC_WRITE, 0, nullptr, OPEN_ALWAYS,
                             FILE_ATTRIBUTE_NORMAL, nullptr);
        if (lock.h != INVALID_HANDLE_VALUE || GetLastError() != ERROR_SHARING_VIOLATION)
            break;
        Sleep(30);
    }
    require(lock.h != INVALID_HANDLE_VALUE, tr(L"本机配对身份正由其他程序使用",L"Another process is using this PC's pairing identity"));
    auto path = root / L"identity.dpapi";
    auto raw = file(path, 128 * 1024);
    auto out = std::make_shared<Identity>();
    Bytes priv;
    if (!raw.empty()) {
        auto plain = protect(raw, false);
        auto a = plain.find('\0'), b = plain.find('\0', a + 1);
        require(a != plain.npos && b != plain.npos, tr(L"已保存身份损坏",L"Saved identity is damaged"));
        out->uid = plain.substr(0, a);
        out->pem = plain.substr(a + 1, b - a - 1);
        priv = plain.substr(b + 1);
        OPENSSL_cleanse(plain.data(), plain.size());
    } else {
        auto old = legacy(true);
        if (!old["certificate"].empty() || !old["key"].empty()) {
            out->pem = old["certificate"];
            priv = std::move(old["key"]);
            out->uid = old["uniqueid"];
        } else {
            out->key = Key(EVP_RSA_gen(2048));
            require(!!out->key, tr(L"创建身份失败",L"Identity creation failed"));
            out->cert = generateCertificate(out->key.get());
            out->pem = pem(out->cert.get());
            Bio b(BIO_new(BIO_s_mem()));
            require(!!b, tr(L"内存不足",L"Out of memory"));
            good(PEM_write_bio_PrivateKey(b.get(), out->key.get(), nullptr, nullptr, 0, nullptr, nullptr));
            priv = bioData(b.get());
        }
        if (out->uid.empty())
            out->uid = hex(random(8));
    }
    if (!out->cert)
        out->cert = parseCert(out->pem);
    if (!out->key)
        out->key = parseKey(priv);
    require(out->cert && out->key && X509_check_private_key(out->cert.get(), out->key.get()) == 1 &&
                out->uid.size() <= 16 && out->uid.find_first_not_of("0123456789abcdefABCDEF") == Bytes::npos,
            tr(L"本机原有配对身份无效，已保留原文件",L"The previous local pairing identity is invalid. Original files retained."));
    if (raw.empty()) {
        Bytes plain = out->uid + '\0' + out->pem + '\0' + priv;
        atomicWrite(path, protect(plain, true));
        OPENSSL_cleanse(plain.data(), plain.size());
    }
    OPENSSL_cleanse(priv.data(), priv.size());
    return out;
}
Cert pinFor(const Bytes &id) {
    auto p = pinPath(id);
    auto s = file(p, 65536);
    if (s.empty()) {
        auto m = legacy(false);
        for (auto &[k, v] : m) {
            auto split = k.find("\\uuid");
            if (split == k.npos || _stricmp(id.c_str(), v.c_str()) != 0)
                continue;
            auto it = m.find(k.substr(0, split) + "\\srvcert");
            if (it != m.end() && parseCert(it->second)) {
                s = it->second;
                atomicWrite(p, s);
                break;
            }
        }
    }
    if (s.empty())
        return {};
    auto x = parseCert(s);
    require(!!x, tr(L"已保存的主机证书无效，请重新配对",L"Invalid saved host certificate. Pair again."));
    return x;
}
void savePin(const Bytes &id, const Bytes &cert) {
    auto old = pinFor(id);
    auto x = parseCert(cert);
    require(x && (!old || X509_cmp(old.get(), x.get()) == 0), tr(L"此主机证书已更改，原配对未被覆盖",L"Host certificate changed. Existing pairing data retained."));
    atomicWrite(pinPath(id), cert);
}
} // namespace mrg::moon
