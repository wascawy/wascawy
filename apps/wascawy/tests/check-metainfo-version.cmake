# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Fails unless the AppStream metadata's first (newest) <release> is
# VERSION, so a release can't go out without its changelog entry.
#   cmake -DVERSION=x.y.z -DMETAINFO=path -P check-metainfo-version.cmake
file(READ "${METAINFO}" xml)
string(REGEX MATCH "<release[^>]* version=\"([^\"]+)\"" match "${xml}")
if(NOT CMAKE_MATCH_1 STREQUAL VERSION)
    message(FATAL_ERROR "The newest <release> in ${METAINFO} is '${CMAKE_MATCH_1}', "
        "but the app's version is ${VERSION}: add a <release version=\"${VERSION}\"> entry.")
endif()
message(STATUS "metainfo's newest release is ${VERSION}")
