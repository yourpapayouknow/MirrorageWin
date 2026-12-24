#pragma once
#include "head.h"
namespace mrg {
UiWidget aboutPicture(bool portrait,float size);
void reloadAboutPicture(UiWidget widget);
void releaseAboutPicture(UiWidget widget);
bool refreshAboutAvatar();
int testAboutAvatar(bool live);
std::wstring currentGeo();
std::wstring readLegal(bool privacy,const std::wstring& geo);
bool testLegalRoutes();
}
