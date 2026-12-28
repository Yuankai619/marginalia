/** For each line of `a` and of `b`, whether the other text has it too, in the same order. */
export function commonLines(a: string, b: string): [boolean[], boolean[]] {
  const left = a.split("\n");
  const right = b.split("\n");
  const inLeft = left.map(() => false);
  const inRight = right.map(() => false);
  let start = 0;
  while (
    start < left.length &&
    start < right.length &&
    left[start] === right[start]
  ) {
    inLeft[start] = inRight[start] = true;
    start++;
  }
  let end = 0;
  while (
    end < left.length - start &&
    end < right.length - start &&
    left[left.length - 1 - end] === right[right.length - 1 - end]
  ) {
    inLeft[left.length - 1 - end] = inRight[right.length - 1 - end] = true;
    end++;
  }
  const rows = left.length - start - end;
  const cols = right.length - start - end;
  // Notes are a few hundred lines; for something huge, marking the whole middle is good enough.
  if (rows * cols > 4_000_000) return [inLeft, inRight];
  const width = cols + 1;
  const longest = new Uint32Array((rows + 1) * width);
  for (let i = rows - 1; i >= 0; i--)
    for (let j = cols - 1; j >= 0; j--)
      longest[i * width + j] =
        left[start + i] === right[start + j]
          ? longest[(i + 1) * width + j + 1] + 1
          : Math.max(longest[(i + 1) * width + j], longest[i * width + j + 1]);
  for (let i = 0, j = 0; i < rows && j < cols; )
    if (left[start + i] === right[start + j])
      inLeft[start + i++] = inRight[start + j++] = true;
    else if (longest[(i + 1) * width + j] >= longest[i * width + j + 1]) i++;
    else j++;
  return [inLeft, inRight];
}
