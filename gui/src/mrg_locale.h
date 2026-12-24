#pragma once
#include <windows.h>
#include <atomic>

namespace mrg {
// Resolve the language shared by the GUI and its inherited worker process.
inline bool sysEnglish(){return PRIMARYLANGID(GetUserDefaultUILanguage())!=LANG_CHINESE;}
inline std::atomic<bool>& localeState(){
    static std::atomic<bool> english{[](){
        wchar_t value[16]{};
        const auto n=GetEnvironmentVariableW(L"MIRRORAGE_UI_LANGUAGE",value,16);
        if(n>0&&n<16){
            if(lstrcmpiW(value,L"en")==0)return true;
            if(lstrcmpiW(value,L"zh-CN")==0)return false;
        }
        return sysEnglish();
    }()};
    return english;
}
inline bool localeEnglish(){return localeState().load(std::memory_order_relaxed); }
inline void setLocale(int mode){
    localeState().store(mode==2||(mode==0&&sysEnglish()),std::memory_order_relaxed);
    SetEnvironmentVariableW(L"MIRRORAGE_UI_LANGUAGE",localeEnglish()?L"en":L"zh-CN");
}
inline const wchar_t* tr(const wchar_t* zh,const wchar_t* en){return localeEnglish()?en:zh;}
}
