//! Which lines two versions of a text share, for showing them next to each other (apps/web/src/lib/diff.ts).

/// Notes are a few hundred lines; for something huge, marking the whole middle is good enough.
const LIMIT: usize = 4_000_000;

/// For each line of `a` and of `b`, whether the other text has it too, in the same order.
pub fn common_lines(a: &str, b: &str) -> (Vec<bool>, Vec<bool>) {
    let (left, right): (Vec<_>, Vec<_>) = (a.split('\n').collect(), b.split('\n').collect());
    let (mut in_left, mut in_right) = (vec![false; left.len()], vec![false; right.len()]);
    let start = left.iter().zip(&right).take_while(|(a, b)| a == b).count();
    let room = left.len().min(right.len()) - start;
    let end = left.iter().rev().zip(right.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
    in_left[..start].fill(true);
    in_right[..start].fill(true);
    let (left_end, right_end) = (left.len() - end, right.len() - end);
    in_left[left_end..].fill(true);
    in_right[right_end..].fill(true);
    let (rows, columns) = (left_end - start, right_end - start);
    if rows * columns > LIMIT {
        return (in_left, in_right);
    }
    let at = |i: usize, j: usize| i * (columns + 1) + j;
    let mut longest = vec![0u32; (rows + 1) * (columns + 1)];
    for i in (0..rows).rev() {
        for j in (0..columns).rev() {
            longest[at(i, j)] = if left[start + i] == right[start + j] {
                longest[at(i + 1, j + 1)] + 1
            } else {
                longest[at(i + 1, j)].max(longest[at(i, j + 1)])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < rows && j < columns {
        if left[start + i] == right[start + j] {
            in_left[start + i] = true;
            in_right[start + j] = true;
            i += 1;
            j += 1;
        } else if longest[at(i + 1, j)] >= longest[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    (in_left, in_right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_what_both_have() {
        let (left, right) = common_lines("a\nb\nc\nd", "a\nx\nc\ny\nd");
        assert_eq!(left, [true, false, true, true]);
        assert_eq!(right, [true, false, true, false, true]);
        assert_eq!(common_lines("same", "same"), (vec![true], vec![true]));
        assert_eq!(common_lines("a\na", "a"), (vec![true, false], vec![true]));
        assert_eq!(common_lines("", "x"), (vec![false], vec![false]));
    }
}
