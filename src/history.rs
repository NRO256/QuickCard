//! 汎用 Undo / Redo 変更履歴スタック（一覧画面・編集画面共通）。

use std::collections::VecDeque;

/// 既定の最大履歴保持数。
pub const DEFAULT_MAX_HISTORY: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
struct HistoryEntry<T> {
    label: String,
    snapshot: T,
}

/// 状態スナップショット型の Undo / Redo 履歴管理。
#[derive(Debug, Clone)]
pub struct UndoHistory<T> {
    max_depth: usize,
    undo_stack: VecDeque<HistoryEntry<T>>,
    redo_stack: Vec<HistoryEntry<T>>,
}

impl<T> Default for UndoHistory<T> {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_HISTORY)
    }
}

impl<T> UndoHistory<T> {
    pub fn new(max_depth: usize) -> Self {
        Self {
            max_depth: max_depth.max(1),
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn next_undo_label(&self) -> Option<&str> {
        self.undo_stack.back().map(|e| e.label.as_str())
    }

    pub fn next_redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|e| e.label.as_str())
    }

    /// 変更前のスナップショットを履歴へ積む（Redo スタックはクリア）。
    pub fn push(&mut self, label: impl Into<String>, before_snapshot: T) {
        if self.undo_stack.len() >= self.max_depth {
            let _ = self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(HistoryEntry {
            label: label.into(),
            snapshot: before_snapshot,
        });
        self.redo_stack.clear();
    }

    /// 次の Undo 対象（ラベルとスナップショット）を参照する（保存前検証用）。
    pub fn peek_undo(&self) -> Option<(&str, &T)> {
        self.undo_stack
            .back()
            .map(|e| (e.label.as_str(), &e.snapshot))
    }

    /// 次の Redo 対象（ラベルとスナップショット）を参照する（保存前検証用）。
    pub fn peek_redo(&self) -> Option<(&str, &T)> {
        self.redo_stack
            .last()
            .map(|e| (e.label.as_str(), &e.snapshot))
    }

    /// Undo を確定し、現在のスナップショットを Redo スタックへ移す。
    pub fn commit_undo(&mut self, current_snapshot: T) -> Option<(String, T)> {
        let entry = self.undo_stack.pop_back()?;
        let label = entry.label.clone();
        self.redo_stack.push(HistoryEntry {
            label: entry.label,
            snapshot: current_snapshot,
        });
        Some((label, entry.snapshot))
    }

    /// Redo を確定し、現在のスナップショットを Undo スタックへ移す。
    pub fn commit_redo(&mut self, current_snapshot: T) -> Option<(String, T)> {
        let entry = self.redo_stack.pop()?;
        let label = entry.label.clone();
        if self.undo_stack.len() >= self.max_depth {
            let _ = self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(HistoryEntry {
            label: entry.label,
            snapshot: current_snapshot,
        });
        Some((label, entry.snapshot))
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_undo_redo_lifecycle_and_branch_clear() {
        let mut h = UndoHistory::new(10);
        assert!(!h.can_undo());
        assert!(!h.can_redo());

        let mut cur = 0;
        h.push("追加1", cur);
        cur = 1;
        h.push("追加2", cur);
        cur = 2;

        assert_eq!(h.next_undo_label(), Some("追加2"));
        assert_eq!(h.peek_undo(), Some(("追加2", &1)));

        let (lbl, prev) = h.commit_undo(cur).expect("undo 1");
        assert_eq!(lbl, "追加2");
        assert_eq!(prev, 1);
        cur = prev;
        assert!(h.can_redo());
        assert_eq!(h.next_redo_label(), Some("追加2"));

        let (lbl2, next) = h.commit_redo(cur).expect("redo 1");
        assert_eq!(lbl2, "追加2");
        assert_eq!(next, 2);
        cur = next;
        assert!(!h.can_redo());

        // Undo 後に新しい操作を積むと Redo スタックがクリアされる
        let (_, prev2) = h.commit_undo(cur).expect("undo 2");
        cur = prev2;
        assert!(h.can_redo());
        h.push("別操作", cur);
        assert!(!h.can_redo());
        assert_eq!(h.next_undo_label(), Some("別操作"));
    }

    #[test]
    fn test_max_depth_evicts_oldest() {
        let mut h = UndoHistory::new(2);
        h.push("op1", 1);
        h.push("op2", 2);
        h.push("op3", 3);
        assert_eq!(h.undo_len(), 2);

        let (l1, s1) = h.commit_undo(4).expect("undo op3");
        assert_eq!((l1.as_str(), s1), ("op3", 3));
        let (l2, s2) = h.commit_undo(3).expect("undo op2");
        assert_eq!((l2.as_str(), s2), ("op2", 2));
        assert!(h.commit_undo(2).is_none());
    }

    #[test]
    fn test_clear_zero_depth_and_peek_redo() {
        let mut h = UndoHistory::new(0);
        h.push("op1", 10);
        h.push("op2", 20);
        // max_depth=0 は最小 1 へクランプされる
        assert_eq!(h.undo_len(), 1);
        assert_eq!(h.peek_undo(), Some(("op2", &20)));

        let (_, prev) = h.commit_undo(30).expect("undo");
        assert_eq!(prev, 20);
        assert_eq!(h.peek_redo(), Some(("op2", &30)));
        assert_eq!(h.redo_len(), 1);

        h.clear();
        assert!(!h.can_undo());
        assert!(!h.can_redo());
        assert_eq!(h.peek_undo(), None);
        assert_eq!(h.peek_redo(), None);
    }
}
