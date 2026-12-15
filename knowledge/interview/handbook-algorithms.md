# Practise algorithms and debugging

## Choose a structure by the operation

Write down the operation that dominates your solution and how often it runs. For membership queries, scanning an unsorted array costs linear time per query. A hash set needs extra memory and typically answers each query in constant time. A sorted array permits logarithmic search but takes work to prepare.

**Try it.** For one lookup, compare scanning with building an index. Now repeat for many lookups on unchanged data. Include the setup time and extra space when you explain why your choice changed.

[Handbook source](https://www.techinterviewhandbook.org/algorithms/study-cheatsheet/)

## Test an array boundary before moving a pointer

Use a pair of indices when a property lets you discard a whole range. For a sorted array and a target sum, a sum below target rules out pairing the left value with any remaining smaller right value. Advance the left index. Stop before the two positions coincide.

**Try it.** Try target 6 on an empty array, on [3] and on [3, 3]. Only the last has two distinct positions. Now try an unsorted array and explain which part of the argument breaks.

[Handbook source](https://www.techinterviewhandbook.org/algorithms/array/)

## Define what counts as a character match

Before choosing a string technique, agree on case, punctuation and the units you are comparing. If the task is to compare letter inventories, a frequency table preserves duplicates. A set loses that information.

**Try it.** With exact character matching, compare "aab" with "abb". Both sets contain the same letters but the counts differ. For a palindrome check, use inward-moving pointers instead and test both empty input and an even-length match.

[Handbook source](https://www.techinterviewhandbook.org/algorithms/string/)

## Write the smaller problem beside the stopping rule

For a path count in a tree, an empty subtree contributes zero paths and a leaf contributes one. At any other node, add the counts from its children. Each call moves closer to a leaf. A chain of nodes uses more call-stack space than a balanced tree of the same size.

**Try it.** Trace a root with only a left child. Which call returns zero? Memoization helps when calls repeat the same subproblem. Explain why a traversal of an ordinary tree already visits each node once.

[Handbook source](https://www.techinterviewhandbook.org/algorithms/recursion/)

## Use a sorted order without losing ties

To merge two sorted runs, compare the first remaining value on each side. Take the smaller and repeat, then copy the remaining tail. Taking from the left on equal keys preserves input order across runs. Merge sort repeats this over progressively larger runs in O(n log n) time with O(n) auxiliary array space.

**Try it.** Merge [2a, 4] and [2b, 3] by numeric key. Expect [2a, 2b, 3, 4]. Now locate the first key 2 by binary search. Move the upper bound to the matching position and continue left so an earlier match stays in range.

[Handbook source](https://www.techinterviewhandbook.org/algorithms/sorting-searching/)

## Avoid a floating-point boundary in an integer problem

To find the positive divisors of a positive integer, try candidates from one while the candidate squared is at most the input. Each divisor pairs with the integer quotient. Emit the square root only once for a perfect square. In a fixed-width integer language, compare the candidate with the integer quotient to avoid overflowing a product.

**Try it.** Trace 36. Candidates 1, 2, 3, 4 and 6 produce pairs, but 6 pairs with itself. What changes for input 1? Define the domain before applying this method to zero.

[Handbook source](https://www.techinterviewhandbook.org/algorithms/math/)

## Define what touching means

Two axis-aligned rectangles have positive overlap area when their projections overlap by a positive length on both axes. On each axis, subtract the greater lower bound from the smaller upper bound. A zero length means the rectangles touch without sharing area.

**Try it.** Compare the rectangles from (0,0) to (3,2) and from (3,1) to (5,4). The shared width is zero. Shift the second rectangle one unit left and the shared area becomes one. Decide how to handle a rectangle with zero height.

[Handbook source](https://www.techinterviewhandbook.org/algorithms/geometry/)

## Choose problems by the decision they teach

Start with duplicate detection, then try a two-pointer array problem, a graph traversal and a dynamic program. After each, explain the condition that makes its method work. Revisit a missed method on a different input after a break.

**Try it.** At the pinned revision, 60 of the 61 distinct linked problem slugs appear in the 150-exercise roadmap. For the missing ordered-sum problem, use positive steps 1 and 2. How many sequences reach 3? There are three. Count ways by their last step, with one way to reach zero. Reversing the loop order can count combinations instead of sequences.

[Handbook source](https://www.techinterviewhandbook.org/best-practice-questions/)

## Exercise: read the digits along a tree path

Each node holds one decimal digit. Add the numbers spelled by paths from the root to each leaf. Carry the current prefix into each child. On entering a node, multiply the previous prefix by ten and add this digit. Add to the total only at a leaf.

**Try it.** Trace a root 2 with left leaf 0 and right child 4 whose only child is 1. The paths represent 20 and 241, so the total is 261. An empty tree gives zero. Describe why counting the intermediate 24 is wrong. An explicit stack of node-prefix pairs avoids deep recursion and visits each node once.

For a graded attempt, choose [Add the numbers at the leaves](../exercises/151-sum-root-to-leaf-numbers.yaml) in the exercise list.

[Handbook source](https://www.techinterviewhandbook.org/blog/summing-root-to-leaf-numbers/)

## Exercise: isolate a skipped item

A loop removes invalid items from a list by index and increments the index after every check. On [bad, bad, good], it leaves a bad item behind. Before changing the code, predict which item shifts into index zero after the first deletion.

**Try it.** Trace the index beside the list. After removal, keep the index on the shifted item, or build a new list of valid entries. The latter takes extra space but avoids repeated shifts. Check all-valid, all-invalid, adjacent-invalid and empty inputs. Explain why a test with only one invalid entry could pass before the fix.

[Handbook source](https://www.techinterviewhandbook.org/blog/why-you-should-include-debugging-in-the-interview-process/)
