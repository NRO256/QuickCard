//! `windows-sys 0.59` に未収録・別クレート配置の Win32 FFI 最小定義。

use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};

pub(crate) const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
pub(crate) const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

pub(crate) const LVM_GETHEADER: u32 = 0x101F;
pub(crate) const LVM_SETBKCOLOR: u32 = 0x1001;
pub(crate) const LVM_SETTEXTBKCOLOR: u32 = 0x1026;
pub(crate) const LVM_SETTEXTCOLOR: u32 = 0x1024;
pub(crate) const LVM_SETEXTENDEDLISTVIEWSTYLE: u32 = 0x1036;
pub(crate) const LVM_GETITEMCOUNT: u32 = 0x1004;
pub(crate) const LVM_DELETEALLITEMS: u32 = 0x1009;
pub(crate) const LVM_INSERTITEMW: u32 = 0x104D;
pub(crate) const LVM_SETITEMTEXTW: u32 = 0x1074;
pub(crate) const LVM_INSERTCOLUMNW: u32 = 0x1061;
pub(crate) const LVM_GETCOLUMNWIDTH: u32 = 0x101D;
pub(crate) const LVM_SETCOLUMNWIDTH: u32 = 0x101E;
pub(crate) const LVM_SETITEMSTATE: u32 = 0x102B;
pub(crate) const LVM_GETITEMSTATE: u32 = 0x102C;
pub(crate) const LVM_GETNEXTITEM: u32 = 0x100C;
pub(crate) const LVM_ENSUREVISIBLE: u32 = 0x1013;
pub(crate) const LVM_GETITEMRECT: u32 = 0x100E;
pub(crate) const LVM_HITTEST: u32 = 0x1012;
pub(crate) const LVM_SETEMPTYTEXT: u32 = 0x10B0;
pub(crate) const LVIR_BOUNDS: i32 = 0;
pub(crate) const LVHT_ONITEMSTATEICON: u32 = 0x0008;

pub(crate) const LVS_NOCOLUMNHEADER: u32 = 0x4000;
pub(crate) const LVS_EX_FULLROWSELECT: u32 = 0x0000_0020;
pub(crate) const LVS_EX_CHECKBOXES: u32 = 0x0000_0004;
pub(crate) const LVS_EX_LABELTIP: u32 = 0x0000_4000;
pub(crate) const LVS_EX_DOUBLEBUFFER: u32 = 0x0001_0000;

pub(crate) const LVIS_FOCUSED: u32 = 0x0001;
pub(crate) const LVIS_SELECTED: u32 = 0x0002;
pub(crate) const LVIS_STATEIMAGEMASK: u32 = 0xF000;

pub(crate) const LVNI_FOCUSED: u32 = 0x0001;
pub(crate) const LVNI_SELECTED: u32 = 0x0002;

pub(crate) const LVIF_TEXT: u32 = 0x0001;
pub(crate) const LVIF_STATE: u32 = 0x0008;

pub(crate) const LVCF_FMT: u32 = 0x0001;
pub(crate) const LVCF_WIDTH: u32 = 0x0002;
pub(crate) const LVCF_TEXT: u32 = 0x0004;
pub(crate) const LVCF_SUBITEM: u32 = 0x0008;
pub(crate) const LVCFMT_LEFT: i32 = 0;

pub(crate) const HDM_GETITEMW: u32 = 0x120B;
pub(crate) const HDM_SETITEMW: u32 = 0x120C;
pub(crate) const HDI_FORMAT: u32 = 0x0004;
pub(crate) const HDF_SORTUP: i32 = 0x0400;
pub(crate) const HDF_SORTDOWN: i32 = 0x0200;

pub(crate) const SB_SETPARTS: u32 = 0x0404;
pub(crate) const SB_GETPARTS: u32 = 0x0406;
pub(crate) const SB_GETRECT: u32 = 0x040A;
pub(crate) const SB_SETTEXTW: u32 = 0x040B;
pub(crate) const SB_GETTEXTLENGTHW: u32 = 0x040C;
pub(crate) const SB_GETTEXTW: u32 = 0x040D;
pub(crate) const SB_SETBKCOLOR: u32 = 0x2001;

pub(crate) const NM_CUSTOMDRAW: u32 = 0u32.wrapping_sub(12);
pub(crate) const NM_DBLCLK: u32 = 0u32.wrapping_sub(3);
pub(crate) const NM_RETURN: u32 = 0u32.wrapping_sub(4);
pub(crate) const LVN_ITEMCHANGED: u32 = 0u32.wrapping_sub(101);
pub(crate) const LVN_COLUMNCLICK: u32 = 0u32.wrapping_sub(108);

pub(crate) const CDDS_PREPAINT: u32 = 0x0000_0001;
pub(crate) const CDDS_POSTPAINT: u32 = 0x0000_0002;
pub(crate) const CDDS_ITEM: u32 = 0x0001_0000;
pub(crate) const CDDS_ITEMPREPAINT: u32 = CDDS_ITEM | CDDS_PREPAINT;
pub(crate) const CDDS_ITEMPOSTPAINT: u32 = CDDS_ITEM | CDDS_POSTPAINT;
pub(crate) const CDIS_SELECTED: u32 = 0x0001;
pub(crate) const CDRF_DODEFAULT: isize = 0x0000_0000;
pub(crate) const CDRF_NOTIFYPOSTPAINT: isize = 0x0000_0010;
pub(crate) const CDRF_NOTIFYITEMDRAW: isize = 0x0000_0020;

pub(crate) const EM_GETSEL: u32 = 0x00B0;
pub(crate) const EM_SETSEL: u32 = 0x00B1;
pub(crate) const EM_REPLACESEL: u32 = 0x00C2;
pub(crate) const EM_SETLIMITTEXT: u32 = 0x00C5;
pub(crate) const EM_SETPASSWORDCHAR: u32 = 0x00CC;
pub(crate) const EM_SETCUEBANNER: u32 = 0x1501;
pub(crate) const ES_PASSWORD_U32: u32 = 0x0020;
pub(crate) const PASSWORD_MASK_CHAR: usize = 0x25CF;
pub(crate) const DM_GETDEFID: u32 = 0x0400;
pub(crate) const DC_HASDEFID: u32 = 0x534B;

pub(crate) const CB_ADDSTRING: u32 = 0x0143;
pub(crate) const CB_RESETCONTENT: u32 = 0x014B;
pub(crate) const CB_GETCURSEL: u32 = 0x0147;
pub(crate) const CB_GETLBTEXT: u32 = 0x0148;
pub(crate) const CB_GETLBTEXTLEN: u32 = 0x0149;
pub(crate) const CB_SETCURSEL: u32 = 0x014E;
pub(crate) const CB_GETDROPPEDSTATE: u32 = 0x0157;
pub(crate) const CB_SETEDITSEL: u32 = 0x0142;
pub(crate) const CBN_SELCHANGE: u32 = 1;
pub(crate) const CBN_EDITCHANGE: u32 = 5;

pub(crate) const LB_ADDSTRING: u32 = 0x0180;
pub(crate) const LB_RESETCONTENT: u32 = 0x0184;
pub(crate) const LB_GETCURSEL: u32 = 0x0188;
pub(crate) const LB_SETCURSEL: u32 = 0x0186;
pub(crate) const LBN_SELCHANGE: u32 = 1;

pub(crate) const EN_CHANGE: u32 = 0x0300;
pub(crate) const BN_CLICKED: u32 = 0;

pub(crate) const GMEM_MOVEABLE: u32 = 0x0002;
pub(crate) const CF_UNICODETEXT: u32 = 13;

pub(crate) const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
pub(crate) const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
pub(crate) const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
pub(crate) const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;

pub(crate) const SS_NOPREFIX: u32 = 0x0000_0080;
pub(crate) const SS_LEFT: u32 = 0x0000_0000;
pub(crate) const SS_RIGHT: u32 = 0x0000_0002;
pub(crate) const SS_CENTERIMAGE: u32 = 0x0000_0200;

pub(crate) const WPF_RESTORETOMAXIMIZED: u32 = 0x0002;

pub(crate) const MF_SEPARATOR: u32 = 0x0000_0800;
pub(crate) const MF_STRING: u32 = 0x0000_0000;
pub(crate) const MF_POPUP: u32 = 0x0000_0010;
pub(crate) const MF_CHECKED: u32 = 0x0000_0008;
pub(crate) const MF_UNCHECKED: u32 = 0x0000_0000;
pub(crate) const MF_GRAYED: u32 = 0x0000_0001;
pub(crate) const MF_ENABLED: u32 = 0x0000_0000;
pub(crate) const MF_BYCOMMAND: u32 = 0x0000_0000;

pub(crate) const TPM_RIGHTBUTTON: u32 = 0x0002;
pub(crate) const TPM_RETURNCMD: u32 = 0x0100;

pub(crate) const CLR_NONE: u32 = 0xFFFF_FFFF;

pub(crate) const WM_SETREDRAW: u32 = 0x000B;
pub(crate) const WM_GETDLGCODE: u32 = 0x0087;
pub(crate) const WM_IME_STARTCOMPOSITION: u32 = 0x010D;
pub(crate) const WM_IME_ENDCOMPOSITION: u32 = 0x010E;
pub(crate) const DLGC_WANTMESSAGE: isize = 0x0004;

pub(crate) const WS_EX_DLGMODALFRAME: u32 = 0x0000_0001;
pub(crate) const WS_EX_CLIENTEDGE: u32 = 0x0000_0200;
pub(crate) const WS_MAXIMIZEBOX_U32: u32 = 0x0001_0000;

pub(crate) const GWLP_USERDATA: i32 = -21;

pub(crate) const SW_SHOWNORMAL: i32 = 1;
pub(crate) const SW_SHOWMAXIMIZED: i32 = 3;
pub(crate) const SW_RESTORE: i32 = 9;
pub(crate) const SW_SHOW: i32 = 5;

pub(crate) const DT_CENTER: u32 = 0x0000_0001;
pub(crate) const DT_VCENTER: u32 = 0x0000_0004;
pub(crate) const DT_SINGLELINE: u32 = 0x0000_0020;
pub(crate) const DT_WORDBREAK: u32 = 0x0000_0010;
pub(crate) const DT_CALCRECT: u32 = 0x0000_0400;
pub(crate) const DT_NOPREFIX: u32 = 0x0000_0800;
pub(crate) const DT_LEFT: u32 = 0x0000_0000;
pub(crate) const DT_END_ELLIPSIS: u32 = 0x0000_8000;

pub(crate) const BM_GETCHECK: u32 = 0x00F0;
pub(crate) const BM_SETCHECK: u32 = 0x00F1;
pub(crate) const BST_UNCHECKED: usize = 0;
pub(crate) const BST_CHECKED: usize = 1;
pub(crate) const BST_INDETERMINATE: usize = 2;
pub(crate) const BS_TYPEMASK_U32: u32 = 0x0000_000F;
pub(crate) const BS_PUSHBUTTON_U32: u32 = 0x0000_0000;
pub(crate) const BS_DEFPUSHBUTTON_U32: u32 = 0x0000_0001;
pub(crate) const BS_3STATE_U32: u32 = 0x0000_0005;

pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

pub(crate) const fn loword(l: usize) -> u16 {
    (l & 0xFFFF) as u16
}

pub(crate) const fn hiword(l: usize) -> u16 {
    ((l >> 16) & 0xFFFF) as u16
}

pub(crate) const fn lparam_x(lp: LPARAM) -> i32 {
    (lp as u16) as i16 as i32
}

pub(crate) const fn lparam_y(lp: LPARAM) -> i32 {
    ((lp >> 16) as u16) as i16 as i32
}

pub(crate) const fn make_int_resource(id: u16) -> *const u16 {
    core::ptr::without_provenance::<u16>(id as usize)
}

pub(crate) fn state_to_checked(state: u32) -> bool {
    ((state & LVIS_STATEIMAGEMASK) >> 12) == 2
}

pub(crate) fn checked_to_state(checked: bool) -> u32 {
    if checked { 2u32 << 12 } else { 1u32 << 12 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_state_to_checked_masks_high_bits() {
        assert!(state_to_checked(checked_to_state(true)));
        assert!(!state_to_checked(checked_to_state(false)));
        // 上位ビット（0xFFFF_0000）が立っていても LVIS_STATEIMAGEMASK で正しく判定できること
        assert!(state_to_checked(0x0001_2000));
        assert!(!state_to_checked(0x0001_1000));
        assert!(!state_to_checked(0x0002_0000));
    }
}

pub(crate) type SubclassProc = Option<
    unsafe extern "system" fn(
        hwnd: HWND,
        msg: u32,
        w_param: WPARAM,
        l_param: LPARAM,
        id_subclass: usize,
        ref_data: usize,
    ) -> isize,
>;

#[repr(C)]
pub(crate) struct ComboBoxInfo {
    pub(crate) cb_size: u32,
    pub(crate) rc_item: windows_sys::Win32::Foundation::RECT,
    pub(crate) rc_button: windows_sys::Win32::Foundation::RECT,
    pub(crate) state_button: u32,
    pub(crate) hwnd_combo: HWND,
    pub(crate) hwnd_item: HWND,
    pub(crate) hwnd_list: HWND,
}

#[link(name = "user32")]
unsafe extern "system" {
    pub(crate) fn GetComboBoxInfo(hwnd_combo: HWND, pcbi: *mut ComboBoxInfo) -> BOOL;
}

#[link(name = "uxtheme")]
unsafe extern "system" {
    pub(crate) fn SetWindowTheme(
        hwnd: HWND,
        psz_sub_app_name: *const u16,
        psz_sub_id_list: *const u16,
    ) -> i32;
}

#[link(name = "comctl32")]
unsafe extern "system" {
    pub(crate) fn SetWindowSubclass(
        hwnd: HWND,
        pfn_subclass: SubclassProc,
        id_subclass: usize,
        ref_data: usize,
    ) -> BOOL;
    pub(crate) fn RemoveWindowSubclass(
        hwnd: HWND,
        pfn_subclass: SubclassProc,
        id_subclass: usize,
    ) -> BOOL;
    pub(crate) fn DefSubclassProc(hwnd: HWND, msg: u32, w_param: WPARAM, l_param: LPARAM) -> isize;
}
