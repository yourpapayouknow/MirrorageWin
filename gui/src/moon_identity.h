#pragma once
#include <openssl/ssl.h>
#include <filesystem>
#include <memory>
#include <stdexcept>
#include <string>
namespace mrg::moon {
using Bytes = std::string;
template <class T, auto F> struct OsslFree {
    void operator()(T *p) const noexcept {
        if (p)
            F(p);
    }
};
template <class T, auto F> using Ptr = std::unique_ptr<T, OsslFree<T, F>>;
using Cert = Ptr<X509, X509_free>;
using Key = Ptr<EVP_PKEY, EVP_PKEY_free>;
using Bio = Ptr<BIO, BIO_free_all>;
struct Issue : std::exception {
    std::wstring message;
    explicit Issue(std::wstring text) : message(std::move(text)) {}
};
inline void require(bool ok, const wchar_t *what) {
    if (!ok)
        throw Issue(what);
}
struct Identity {
    Cert cert;
    Key key;
    Bytes pem, uid;
};
std::filesystem::path privateRoot();
std::shared_ptr<const Identity> identity();
Cert pinFor(const std::string &hostId);
void savePin(const std::string &hostId, const Bytes &cert);
Bytes random(size_t size);
Bytes hex(const Bytes &bytes);
Bytes unhex(const Bytes &value);
Bytes digest(const Bytes &in);
Bytes aes(const Bytes &in, const Bytes &key, bool encrypt);
Bytes certSignature(X509 *);
Bytes sign(EVP_PKEY *, const Bytes &);
bool verify(X509 *, const Bytes &, const Bytes &);
Cert parseCert(const Bytes &);
void atomicWrite(const std::filesystem::path &, const Bytes &);
} // namespace mrg::moon
