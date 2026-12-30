# Copyright (C) 2026 Postquant Labs Incorporated
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU Affero General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
#
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
# GNU Affero General Public License for more details.
#
# You should have received a copy of the GNU Affero General Public License
# along with this program.  If not, see <https://www.gnu.org/licenses/>.
#
# SPDX-License-Identifier: AGPL-3.0-or-later

"""
File protection on Windows, where there are no POSIX owners or mode bits.

Windows keeps an access control list (ACL) on each file, naming accounts by
security identifier (SID). These helpers call the Win32 API through
``ctypes``. The module only imports on Windows, so import it behind an
``os.name == "nt"`` check.
"""

from __future__ import annotations

import ctypes
import ctypes.wintypes
import msvcrt
import os
from pathlib import Path

_TOKEN_QUERY = 0x0008
_TOKEN_USER = 1  # TOKEN_INFORMATION_CLASS.TokenUser
_SDDL_REVISION_1 = 1
_GENERIC_WRITE = 0x40000000
_CREATE_NEW = 1
_FILE_ATTRIBUTE_NORMAL = 0x80
_INVALID_HANDLE_VALUE = ctypes.c_void_p(-1).value

_LPVOID = ctypes.c_void_p
_kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
_advapi32 = ctypes.WinDLL("advapi32", use_last_error=True)


class _SecurityAttributes(ctypes.Structure):
    _fields_ = [
        ("nLength", ctypes.wintypes.DWORD),
        ("lpSecurityDescriptor", _LPVOID),
        ("bInheritHandle", ctypes.wintypes.BOOL),
    ]


# Every signature is declared: ctypes otherwise passes and returns 32-bit ints, which truncates handles and pointers.
_kernel32.GetCurrentProcess.argtypes = []
_kernel32.GetCurrentProcess.restype = ctypes.wintypes.HANDLE
_kernel32.CloseHandle.argtypes = [ctypes.wintypes.HANDLE]
_kernel32.CloseHandle.restype = ctypes.wintypes.BOOL
_kernel32.LocalFree.argtypes = [_LPVOID]
_kernel32.LocalFree.restype = _LPVOID
_kernel32.CreateFileW.argtypes = [
    ctypes.wintypes.LPCWSTR,
    ctypes.wintypes.DWORD,
    ctypes.wintypes.DWORD,
    ctypes.POINTER(_SecurityAttributes),
    ctypes.wintypes.DWORD,
    ctypes.wintypes.DWORD,
    ctypes.wintypes.HANDLE,
]
_kernel32.CreateFileW.restype = ctypes.wintypes.HANDLE
_advapi32.OpenProcessToken.argtypes = [
    ctypes.wintypes.HANDLE,
    ctypes.wintypes.DWORD,
    ctypes.POINTER(ctypes.wintypes.HANDLE),
]
_advapi32.OpenProcessToken.restype = ctypes.wintypes.BOOL
_advapi32.GetTokenInformation.argtypes = [
    ctypes.wintypes.HANDLE,
    ctypes.c_int,
    _LPVOID,
    ctypes.wintypes.DWORD,
    ctypes.POINTER(ctypes.wintypes.DWORD),
]
_advapi32.GetTokenInformation.restype = ctypes.wintypes.BOOL
_advapi32.ConvertSidToStringSidW.argtypes = [_LPVOID, ctypes.POINTER(_LPVOID)]
_advapi32.ConvertSidToStringSidW.restype = ctypes.wintypes.BOOL
_advapi32.ConvertStringSecurityDescriptorToSecurityDescriptorW.argtypes = [
    ctypes.wintypes.LPCWSTR,
    ctypes.wintypes.DWORD,
    ctypes.POINTER(_LPVOID),
    _LPVOID,
]
_advapi32.ConvertStringSecurityDescriptorToSecurityDescriptorW.restype = ctypes.wintypes.BOOL


def create_private_file(path: Path) -> int:
    """Create ``path`` for writing, open only to this user, SYSTEM and Administrators.

    The access list is on the file from the moment it exists and takes nothing
    from the folder. It names the user rather than the file's owner, which for
    a file made from an elevated prompt is the Administrators group and would
    lock the user out of it elsewhere. A hard link or a rename on the same
    volume keeps it.

    Returns a file descriptor the caller closes.

    Raises:
        FileExistsError: if ``path`` exists.
        OSError: if the file cannot be created.
    """
    sddl = f"D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;{current_user_sid()})"
    descriptor = _LPVOID()
    if not _advapi32.ConvertStringSecurityDescriptorToSecurityDescriptorW(
        sddl, _SDDL_REVISION_1, ctypes.byref(descriptor), None
    ):
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        attributes = _SecurityAttributes(ctypes.sizeof(_SecurityAttributes), descriptor, False)
        handle = _kernel32.CreateFileW(
            str(path), _GENERIC_WRITE, 0, ctypes.byref(attributes), _CREATE_NEW, _FILE_ATTRIBUTE_NORMAL, None
        )
        error = ctypes.get_last_error()
    finally:
        _kernel32.LocalFree(descriptor)
    if handle == _INVALID_HANDLE_VALUE:
        raise OSError(None, ctypes.FormatError(error), str(path), error)
    try:
        return msvcrt.open_osfhandle(handle, os.O_WRONLY)
    except OSError:
        _kernel32.CloseHandle(handle)
        raise


def current_user_sid() -> str:
    """Return the SID of the user this process runs as, e.g. ``S-1-5-21-...-1000``."""
    token = ctypes.wintypes.HANDLE()
    if not _advapi32.OpenProcessToken(_kernel32.GetCurrentProcess(), _TOKEN_QUERY, ctypes.byref(token)):
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        size = ctypes.wintypes.DWORD()
        # The first call fails by design and reports the size to allocate.
        _advapi32.GetTokenInformation(token, _TOKEN_USER, None, 0, ctypes.byref(size))
        buffer = ctypes.create_string_buffer(size.value)
        if not _advapi32.GetTokenInformation(token, _TOKEN_USER, buffer, size, ctypes.byref(size)):
            raise ctypes.WinError(ctypes.get_last_error())
    finally:
        _kernel32.CloseHandle(token)
    # TOKEN_USER starts with a pointer to the SID, which lies further along the same buffer.
    return _sid_string(_LPVOID.from_buffer(buffer))


def _sid_string(sid: ctypes.c_void_p) -> str:
    text = _LPVOID()
    if not _advapi32.ConvertSidToStringSidW(sid, ctypes.byref(text)):
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        return ctypes.wstring_at(text.value)
    finally:
        _kernel32.LocalFree(text)
