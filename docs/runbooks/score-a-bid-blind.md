# How to score a released bid blind

Use this guide when you are the Authority and want to know two things about a bid that went out: did Final Polish make it
better, and does the Compliance Rail give it the score that a person would. Two people score the bid twice, and nobody
tells them which version is which. The reasons are in
[ADR-0094](../adr/ADR-0094-two-people-score-a-released-bid-without-knowing-which-version-they-read.md).

## Before you start

- Release the bid. There is no test for a bid that was sent back, or that was withdrawn before it was handed in.
- Final Polish must have answered at least one line of the score sheet. Without that, both versions would get the same
  marks, and the app says so.
- Choose two people who did not work on the bid, know the subject, and may read all of it.
- Agree on the largest difference that you accept between a person's score and the Compliance Rail, in points. The first
  pack that you save fixes it for this round.

## Give out the packs

1. Open **Pilot metrics**, and go to **Blind test of the released bid**.
2. Choose **Evaluator 1** and the language of the instructions, and enter the difference that you agreed on.
3. Select **Save the pack…**. Do the same for **Evaluator 2**.
4. Give each person their own pack. The two read the versions in opposite order, and each sheet has its own code.

A pack is a ZIP file with instructions, both versions of the bid, and the score sheet. It is not encrypted. Hand it over
as you would hand over the bid itself, and say nothing about how the versions differ.

## Read the sheets in

1. When both sheets are back, select **Read in a score sheet…** and choose the first file. Do the same for the second.
2. When the app names lines without a mark, send the sheet back to its evaluator. Nothing of it was counted.
3. Read the table. For each evaluator it shows the score before Final Polish, the score as released, the score of the
   Compliance Rail on the day of the release, and whether the difference is within what you agreed on.
4. Look at the last column. It counts the requirements to which the Compliance Rail gave full marks, although the evaluator
   found no answer to them in the released bid.

A corrected sheet replaces the one that the same evaluator sent before. The sheets of an earlier round can still come back
after a new release, and they count for their own round.

## If something goes wrong

| What you see | What to do |
|---|---|
| "The pack was not saved" | Choose another folder. When the difference is still open, nothing was fixed yet. |
| The app says that a file is no score sheet of this tender | Ask for the CSV file with its first line as it was. The code in that line names the evaluator and the round. |
| The versions are plain text files | The bid has more than 5,000 lines, or this PC cannot make Word files. The test is the same. |
