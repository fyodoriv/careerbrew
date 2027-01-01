# Study coach (US-130)

The coach asks one question at a time on a personal machine.
It records two predictions before you answer.
One uses FSRS alone. The other learns from your results.
Part 2 adds the coaching skill and the prompts in `/work`.

## Prediction for #1783

- **Hypothesis**: Serializing answers and replaying the winning row prevents duplicate grades and reviews.
- **Measurement**: Hosted native-cli suite `study_coach` and `careerbrew study stats --json`.
- **Success**: 20 of 20 pairs give exactly 1 graded answer, and 20 card reviews in all. After 50 real answers, skill > 0, Brier <= 0.20 and retention at review >= 0.80.
- **Pivot**: Any 1 missed or duplicate grade or review requires a recovery change. If skill <= 0 after 100 real answers, use FSRS alone.
- **Anchor**: Brier 1950 and Ye, Su and Cao 2022.
