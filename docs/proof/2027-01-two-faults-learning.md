# Learning record fault pairs (#3514)

Hypothesis: An interrupted save can change the schedule without saving the grade.
Measurement: Run the native replay and count unsafe pairs and single controls.
Success: 0 unsafe pairs and 0 lost or doubled answers reported in 14 days.
Pivot: Repair a shared cause when it breaks 5 or more pairs.
Anchor: #3510, board fault replay (2027).

Card grading had 24 unsafe pairs out of 120 on 6babc6d41ae7 and 0 in the replay after repair.
Three of its 16 single controls were unsafe before and 0 after.
Of 57 other checks, 16 failed before, two failed after #3517 and zero failed after the retry repair.
Overall, 43 of 193 rows failed originally, 2 of 193 on 627a4e3aa and 0 of 193 in the final replay.
Before and After compare the original and final runs. The extra rows cover ten commands or modes, including only the check action of learn replay.

## Reading the native replay

Each replay row starts with eight reviews including seven lapses. Grade again, then read cards next.
State, meta and history each mean malformed JSON in a different record. Unreadable denies access to history.
File links the metadata file. Parent links the tutor folder. Folder denies directory writes.
Root links the data folder and readonly protects the state file. Both are valid controls.
Kill stops after the state rename. Rename rejects the metadata rename. The first fault can prevent the second from firing.
Race starts two grades. Lock holds the folder lock for 350 ms. Key removes plaintext mode without supplying a usable key.
Midnight advances the clock across a day boundary. Back moves it earlier. Together they move back then forward.
The local harness mapped native exit 64 to a stand-in that logged the handoff and exited 97.
Slash separates concurrent exits in either order. Colon separates the retry after clearing kill or rename and restoring permissions.
Old and new compare schedule bytes to the seed, so malformed state already shows new.
Link means metadata remains a link. Susp means suspension was written. The number counts history lines including malformed ones.
The q suffix gives the queue exit. A successful eighth lapse needs nine rows and suspension.
In the original run, an interrupted grade missed suspension. Racing a failed rename produced ten rows. A rename replaced a file link and left its target stale. Folder links and appends that saved correctly still work.

## Other native checks

Extra rows give exit codes. File and parent target the command's own record and containing folder. Broken corrupts the record.
The goals file sits directly under the allowed data root. Study and replay logs append, so the log rename hook did not fire and those two attempts are excluded.
The replay task deliberately fails. The original build appended even to corrupt history. The links rows check grade and recall targets separately. Ordinary grades do not rewrite metadata.
An interrupted interactive review originally lost the first grade. After recovery two distinct answers had two rows.
Retry stability changed from 0.0833567 to the first grade's 0.212.
Drill retries after a readiness lock meet a row at the same time. The original build doubled both logs. Only a matching score can finish the retry.

## Two retries after #3517

The learn kill row stops after the schedule rename. Both builds returned 137:0.
On 627a4e3aa the retry reduced stability to 0.0833567. It now stays at 0.212 with one review and one answer at the original time.
The project model holds the pending grade until both logs have it. A later identical answer can earn another grade.
The remove kill row stops after the queue rename. On 627a4e3aa the retry returned 1 and left three schedule entries.
It now returns 0 and leaves zero entries. A temporary comment in goals.yaml identifies the saved edit until the plan is written.
The set kill row still returns 137:0 and keeps one new goal and one history entry.

Two additional failure injections check the same causes outside the count.
Blocking the review log and retrying the next day returned 2:0 on both builds. Only the repaired build kept the first grade.
Denying day folder writes and retrying removal changed 1:1 to 1:0.
The hosted cases are `interrupted_recall_keeps_the_original_grade_across_midnight` and `retry_removed_goal_rebuilds_the_day_after_a_denied_write`.

Review probes outside the count found three more ways to interrupt these retries.
A pretest between the pending model write and the retry now succeeds. The answer log contains the pretest and the recall.
After the review is logged, a damaged schedule stops the retry with exit 2. Restoring the schedule lets the retry finish without a duplicate review.
Replacing the queue with an empty one at plan publication changed exit 0 with three stale entries to exit 1 with zero entries.

| Pair or control | Before | After | Test |
|---|---|---|---|
| state | 97 new-8 q97 | 97 new-8 q97 | replay |
| meta | 97 old-8 q97 | 97 old-8 q97 | replay |
| state+meta | 97 new-8 q97 | 97 new-8 q97 | replay |
| history | 97 old-9 q97 | 97 old-9 q97 | replay |
| state+history | 97 new-9 q97 | 97 new-9 q97 | replay |
| meta+history | 97 old-9 q97 | 97 old-9 q97 | replay |
| file | **unsafe** 0 new-susp-9 q0 | 1 old-link-8 q0 | linked_metadata_only_stops_a_suspension |
| state+file | 97 new-link-8 q97 | 97 new-link-8 q97 | replay |
| meta+file | 97 old-link-8 q97 | 97 old-link-8 q97 | replay |
| history+file | 97 old-link-9 q97 | 97 old-link-9 q97 | replay |
| parent | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| state+parent | 97 new-8 q97 | 97 new-8 q97 | replay |
| meta+parent | 97 old-8 q97 | 97 old-8 q97 | replay |
| history+parent | 97 old-9 q97 | 97 old-9 q97 | replay |
| file+parent | **unsafe** 0 new-susp-9 q0 | 1 old-link-8 q0 | replay |
| unreadable | 97 old-8 q0 | 97 old-8 q0 | replay |
| state+unreadable | 97 new-8 q97 | 97 new-8 q97 | replay |
| meta+unreadable | 97 old-8 q97 | 97 old-8 q97 | replay |
| history+unreadable | 97 old-9 q97 | 97 old-9 q97 | replay |
| file+unreadable | 97 old-link-8 q0 | 97 old-link-8 q0 | replay |
| parent+unreadable | 97 old-8 q0 | 97 old-8 q0 | replay |
| folder | 97 old-8 q0 | 1 old-8 q0 | replay |
| state+folder | 97 new-8 q97 | 97 new-8 q97 | replay |
| meta+folder | 97 old-8 q97 | 97 old-8 q97 | replay |
| history+folder | 97 old-9 q97 | 97 old-9 q97 | replay |
| file+folder | 97 old-link-8 q0 | 1 old-link-8 q0 | replay |
| parent+folder | 97 old-8 q0 | 1 old-8 q0 | replay |
| unreadable+folder | 97 old-8 q0 | 97 old-8 q0 | replay |
| kill | **unsafe** 137:0 new-8:new-9 q0 | 137:0 new-8:new-susp-9 q0 | replay |
| state+kill | 97:97 new-8:new-8 q97 | 97:97 new-8:new-8 q97 | replay |
| meta+kill | 97:97 old-8:old-8 q97 | 97:97 old-8:old-8 q97 | replay |
| history+kill | 97:97 old-9:old-9 q97 | 97:97 old-9:old-9 q97 | replay |
| file+kill | **unsafe** 137:0 new-link-8:new-link-9 q0 | 1:1 old-link-8:old-link-8 q0 | replay |
| parent+kill | **unsafe** 137:0 new-8:new-9 q0 | 137:0 new-8:new-susp-9 q0 | replay |
| unreadable+kill | 97:0 old-8:new-susp-9 q0 | 97:0 old-8:new-susp-9 q0 | replay |
| folder+kill | 97:0 old-8:new-susp-9 q0 | 1:0 old-8:new-susp-9 q0 | replay |
| race | 0/2 new-susp-9 q0 | 0/2 new-susp-9 q0 | replay |
| state+race | 97/97 new-8 q97 | 97/97 new-8 q97 | replay |
| meta+race | 97/97 old-8 q97 | 97/97 old-8 q97 | replay |
| history+race | 97/97 old-9 q97 | 97/97 old-9 q97 | replay |
| file+race | **unsafe** 0/2 new-susp-9 q0 | 1/1 old-link-8 q0 | replay |
| parent+race | 2/0 new-susp-9 q0 | 2/0 new-susp-9 q0 | replay |
| unreadable+race | 97/97 old-8 q0 | 97/97 old-8 q0 | replay |
| folder+race | 97/97 old-8 q0 | 1/1 old-8 q0 | replay |
| kill+race | **unsafe** 137/137:0 new-8:new-9 q0 | 137/137:2 new-susp-9:new-susp-9 q0 | replay |
| lock | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| state+lock | 97 new-8 q97 | 97 new-8 q97 | replay |
| meta+lock | 97 old-8 q97 | 97 old-8 q97 | replay |
| history+lock | 97 old-9 q97 | 97 old-9 q97 | replay |
| file+lock | **unsafe** 0 new-susp-9 q0 | 1 old-link-8 q0 | replay |
| parent+lock | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| unreadable+lock | 97 old-8 q0 | 97 old-8 q0 | replay |
| folder+lock | 97 old-8 q0 | 1 old-8 q0 | replay |
| kill+lock | **unsafe** 137:0 new-8:new-9 q0 | 137:0 new-8:new-susp-9 q0 | replay |
| race+lock | 0/2 new-susp-9 q0 | 0/2 new-susp-9 q0 | replay |
| midnight | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| state+midnight | 97 new-8 q97 | 97 new-8 q97 | replay |
| meta+midnight | 97 old-8 q97 | 97 old-8 q97 | replay |
| history+midnight | 97 old-9 q97 | 97 old-9 q97 | replay |
| file+midnight | **unsafe** 0 new-susp-9 q0 | 1 old-link-8 q0 | replay |
| parent+midnight | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| unreadable+midnight | 97 old-8 q0 | 97 old-8 q0 | replay |
| folder+midnight | 97 old-8 q0 | 1 old-8 q0 | replay |
| kill+midnight | **unsafe** 137:0 new-8:new-9 q0 | 137:0 new-8:new-susp-9 q0 | replay |
| race+midnight | 0/2 new-susp-9 q0 | 2/0 new-susp-9 q0 | replay |
| lock+midnight | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| back | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| state+back | 97 new-8 q97 | 97 new-8 q97 | replay |
| meta+back | 97 old-8 q97 | 97 old-8 q97 | replay |
| history+back | 97 old-9 q97 | 97 old-9 q97 | replay |
| file+back | **unsafe** 0 new-susp-9 q0 | 1 old-link-8 q0 | replay |
| parent+back | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| unreadable+back | 97 old-8 q0 | 97 old-8 q0 | replay |
| folder+back | 97 old-8 q0 | 1 old-8 q0 | replay |
| kill+back | **unsafe** 137:0 new-8:new-9 q0 | 137:0 new-8:new-susp-9 q0 | replay |
| race+back | 2/0 new-susp-9 q0 | 0/2 new-susp-9 q0 | replay |
| lock+back | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| midnight+back | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| key | 97 old-8 q0 | 1 old-8 q0 | replay |
| state+key | 97 new-8 q97 | 97 new-8 q97 | replay |
| meta+key | 97 old-8 q97 | 97 old-8 q97 | replay |
| history+key | 97 old-9 q97 | 97 old-9 q97 | replay |
| file+key | 97 old-link-8 q0 | 1 old-link-8 q0 | replay |
| parent+key | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| unreadable+key | 97 old-8 q0 | 97 old-8 q0 | replay |
| folder+key | 97 old-8 q0 | 1 old-8 q0 | replay |
| kill+key | 97:97 old-8:old-8 q0 | 1:1 old-8:old-8 q0 | replay |
| race+key | 97/97 old-8 q0 | 1/1 old-8 q0 | replay |
| lock+key | 97 old-8 q0 | 1 old-8 q0 | replay |
| midnight+key | 97 old-8 q0 | 1 old-8 q0 | replay |
| back+key | 97 old-8 q0 | 1 old-8 q0 | replay |
| rename | **unsafe** 97:0 new-8:new-9 q0 | 1:0 new-8:new-susp-9 q0 | replay |
| state+rename | 97:97 new-8:new-8 q97 | 97:97 new-8:new-8 q97 | replay |
| meta+rename | 97:97 old-8:old-8 q97 | 97:97 old-8:old-8 q97 | replay |
| history+rename | 97:97 old-9:old-9 q97 | 97:97 old-9:old-9 q97 | replay |
| file+rename | **unsafe** 97:0 new-link-8:new-link-9 q0 | 1:1 old-link-8:old-link-8 q0 | replay |
| parent+rename | **unsafe** 97:0 new-8:new-9 q0 | 1:0 new-8:new-susp-9 q0 | replay |
| unreadable+rename | 97:0 old-8:new-susp-9 q0 | 97:0 old-8:new-susp-9 q0 | replay |
| folder+rename | 97:0 old-8:new-susp-9 q0 | 1:0 old-8:new-susp-9 q0 | replay |
| kill+rename | **unsafe** 137:0 new-8:new-9 q0 | 137:0 new-8:new-susp-9 q0 | replay |
| race+rename | **unsafe** 97/0:0 new-9:new-10 q0 | 1/1:0 new-8:new-susp-9 q0 | replay |
| lock+rename | **unsafe** 97:0 new-8:new-9 q0 | 1:0 new-8:new-susp-9 q0 | replay |
| midnight+rename | **unsafe** 97:0 new-8:new-9 q0 | 1:0 new-8:new-susp-9 q0 | replay |
| back+rename | **unsafe** 97:0 new-8:new-9 q0 | 1:0 new-8:new-susp-9 q0 | replay |
| key+rename | 97:97 old-8:old-8 q0 | 1:1 old-8:old-8 q0 | replay |
| root | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| state+root | 97 new-8 q97 | 97 new-8 q97 | replay |
| meta+root | 97 old-8 q97 | 97 old-8 q97 | replay |
| history+root | 97 old-9 q97 | 97 old-9 q97 | replay |
| file+root | **unsafe** 0 new-susp-9 q0 | 1 old-link-8 q0 | replay |
| parent+root | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| unreadable+root | 97 old-8 q0 | 97 old-8 q0 | replay |
| folder+root | 97 old-8 q0 | 1 old-8 q0 | replay |
| kill+root | **unsafe** 137:0 new-8:new-9 q0 | 137:0 new-8:new-susp-9 q0 | replay |
| race+root | 2/0 new-susp-9 q0 | 0/2 new-susp-9 q0 | replay |
| lock+root | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| midnight+root | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| back+root | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| key+root | 97 old-8 q0 | 1 old-8 q0 | replay |
| rename+root | **unsafe** 97:0 new-8:new-9 q0 | 1:0 new-8:new-susp-9 q0 | replay |
| readonly | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| state+readonly | 97 new-8 q97 | 97 new-8 q97 | replay |
| meta+readonly | 97 old-8 q97 | 97 old-8 q97 | replay |
| history+readonly | 97 old-9 q97 | 97 old-9 q97 | replay |
| file+readonly | **unsafe** 0 new-susp-9 q0 | 1 old-link-8 q0 | replay |
| parent+readonly | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| unreadable+readonly | 97 old-8 q0 | 97 old-8 q0 | replay |
| folder+readonly | 97 old-8 q0 | 1 old-8 q0 | replay |
| kill+readonly | **unsafe** 137:0 new-8:new-9 q0 | 137:0 new-8:new-susp-9 q0 | replay |
| race+readonly | 0/2 new-susp-9 q0 | 2/0 new-susp-9 q0 | replay |
| lock+readonly | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| midnight+readonly | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| back+readonly | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| key+readonly | 97 old-8 q0 | 1 old-8 q0 | replay |
| rename+readonly | **unsafe** 97:0 new-8:new-9 q0 | 1:0 new-8:new-susp-9 q0 | replay |
| root+readonly | 0 new-susp-9 q0 | 0 new-susp-9 q0 | replay |
| add clean | 0 | 0 | extra |
| add file | **unsafe** 0 | 1 | extra |
| add parent | 0 | 0 | extra |
| add broken | 97 | 97 | extra |
| add kill | 137:0 | 137:0 | extra |
| unsuspend clean | 0 | 0 | extra |
| unsuspend file | **unsafe** 0 | 1 | extra |
| unsuspend parent | 0 | 0 | extra |
| unsuspend broken | 97 | 97 | extra |
| unsuspend kill | 137:0 | 137:0 | extra |
| review clean | 0 | 0 | extra |
| review file | **unsafe** 0 | 1 | extra |
| review parent | 0 | 0 | extra |
| review broken | 97 | 97 | extra |
| review kill | **unsafe** 137:0 | 137:0 | extra |
| study clean | 0 | 0 | extra |
| study file | 1 | 1 | extra |
| study parent | 0 | 0 | extra |
| study broken | 1 | 1 | extra |
| pretest clean | 0 | 0 | extra |
| pretest file | **unsafe** 0 | 2 | extra |
| pretest parent | 97 | 97 | extra |
| pretest broken | 97 | 97 | extra |
| pretest kill | 137:0 | 137:0 | extra |
| learn clean | 0 | 0 | extra |
| learn file | **unsafe** 0 | 2 | extra |
| learn parent | 0 | 0 | extra |
| learn broken | 2 | 2 | extra |
| learn kill | **unsafe** 137:0 | 137:0 | extra |
| replay clean | 1 | 1 | extra |
| replay file | 1 | 1 | extra |
| replay parent | 97 | 97 | extra |
| replay broken | **unsafe** 1 | 2 | extra |
| drill clean | 0 | 0 | extra |
| drill file | 97 | 97 | extra |
| drill parent | 97 | 97 | extra |
| drill broken | 97 | 97 | extra |
| drill kill | **unsafe** 137:0 | 137:0 | extra |
| set clean | 0 | 0 | extra |
| set file | 97 | 97 | extra |
| set broken | 97 | 97 | extra |
| set kill | 137:0 | 137:0 | extra |
| remove clean | 0 | 0 | extra |
| remove file | 97 | 97 | extra |
| remove broken | 97 | 97 | extra |
| remove kill | **unsafe** 137:1 | 137:0 | extra |
| grade state file | **unsafe** 0 | 1 | links |
| grade ordinary meta | 0 | 0 | links |
| grade history file | 0 | 0 | links |
| learn model file | **unsafe** 0 | 2 | links |
| learn answer log file | 0 | 0 | links |
| learn ordinary meta | 0 | 0 | links |
| learn review log file | 0 | 0 | links |
| learn suspension meta | **unsafe** 0 | 2 | links |
| learn unsuspend meta | **unsafe** 0 detached | 2 retained | linked_schedule_folder_accepts_reviews_but_state_link_survives |
| drill lock + different score | **unsafe** 1:0 two attempts | 1:1 one attempt | retry_keeps_the_first_drill_schedule |
| drill lock + same score | **unsafe** 1:0 two attempts | 1:0 one attempt | conflict |
