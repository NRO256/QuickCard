//! カテゴリー管理ダイアログ・一括カテゴリー変更ダイアログ。

mod bulk_move;
mod manager;

pub(crate) use bulk_move::show_bulk_move_dialog;
pub(crate) use manager::show_category_manager_dialog;
