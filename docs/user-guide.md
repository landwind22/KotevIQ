# How to take a tender from its documents to a finished bid

Use this guide for the daily work on a bid. It follows one tender from the first file to the outcome, and says at each step
which key does it. Find your role in the table, and read the part that belongs to it.

| Role | What you do | Your screens |
|---|---|---|
| **Department Lead** | Answer the requirements of your section, and write its draft | **My section** |
| **Bid Manager** | Bring in the tender, follow the open work, and find proof in past bids | **Authority Desk**, **Readiness detail**, **Alerts and reminders**, **Operations**, **Organisation** |
| **Authority** | Set the rules, decide on each AI text, release the bid, and close the tender | All of these, **Final Polish** and **Pilot metrics** |

One person can own several sections. The Bid Manager and the Authority see **My section** too when they own one.

Every PC keeps its own copy, so you can work without a connection. Select **Sync Work Pack** when you begin and when you
finish. The header says when this PC last synced, and how many changes wait on it.

## Before the first tender

The Authority does this once:

1. [Start the organisation](runbooks/start-an-organisation.md), and [add each colleague's PC](runbooks/enrol-a-pc.md).
2. Open **Organisation**. Under **Names of your organisation**, enter every name that your own documents use. KotevIQ tells
   your files from those of others by these names. Under **Names of other clients**, enter the clients that no bid may name.

Everybody then does this once, on their own PC, as soon as the first tender is open there. Open **Operations**, or
**My section** as a Department Lead who has a section. Under **Folders of past bids**, select **Choose folder and save** for
each folder that KotevIQ may search, and then **Read new and changed files**. The files stay on that PC, and no colleague finds
them in a search.

## Bring in the tender (Bid Manager or Authority)

1. Open **Organisation**. Under **Start a new tender**, type the title, choose who owns each section, and select **Start this
   tender**. With a shared folder, the tender reaches the other PCs with their next sync. With the hosted service, the service
   has to know the tender first, and no PC finds a new one by itself:
   1. Under **Tenders on this PC**, select **Copy the tender ID**. Send it to the person who runs the service, who
      [adds the tender and the team's PCs](runbooks/operate-the-hosted-work-pack.md#when-a-tender-starts-or-a-pc-joins-or-leaves).
      Until that is done, the header warns that the sync did not finish, and your changes wait on your PC.
   2. When they tell you that the tender is in force, select **Sync Work Pack**.
   3. Then send the ID to each colleague. They enter it under **Join a tender by its ID**, on **Organisation** or on the first
      screen while no tender is open. A Department Lead who has a tender finds it on **My section**.
2. On **Operations**, under **Tender documents**, select **Choose files and read them**. Read the main document first. When the
   buyer sends an addendum, tick **These files are addenda** before you choose its files.
3. Look at **Files read**. When it says that pages could not be read, read those pages yourself. Their requirements are
   missing.
4. The Authority enters the date, the time and the time zone under **Submission deadline**, and selects **Confirm deadline**.
   No reminder goes out before that.
5. Open **Readiness detail** and read the list of requirements against the tender. The app sorts them by rules, and can be
   wrong:
   - For one in the wrong section, use **Move a requirement to another section**.
   - For one that loses the bid when it is not met, use **Make a requirement a gate**.
   - For one that was read wrong, select **Flag as wrong**. The Authority settles the flag.
6. The Authority checks **Rules of this bid**: the least score, and the components that the bid cannot do without.
7. Select **Sync Work Pack**. Each lead sees their section after their own next sync.

## Answer your section (Department Lead)

1. Select **Sync Work Pack**, and read your requirements on **My section**. The link beside each one opens the clause in the
   tender.
2. Select **Publish section to Work Pack**. Until then the section is private on your PC, and you cannot record an answer.
3. For each requirement:
   1. Look for proof under **Search past bids**. A warning beside a passage says that its date has passed, or that it names
      another client. Read the file before you use it.
   2. Select **Attach to requirement**, or use **Attach a file from this PC**. The file stays where it is. KotevIQ records its
      name and its fingerprint. Unless the date of the proof has passed, it also sets the requirement to **Met** and closes
      what was logged as missing for it.
   3. When the proof is only a part of the answer, select **Update status** and choose **Partly met** or **Not met**. Leave
      **Met** only when a reader of the bid finds the whole answer.
   4. When something is missing, select **Log missing item** and say what it is. It goes to the **Action Bucket** with the
      deadline of the tender.
4. Write the draft of your section in any program. Under **Drafts of this section**, choose the file and select **Publish this
   draft**. Text, Word and PDF files work, up to 4 MB. KotevIQ can compare a text file with the rules of the tender. It cannot
   read a Word or PDF draft.
5. Publish a new draft whenever the text changes. The newest one goes into the bid.
6. Select **Sync Work Pack**.

## Follow the open work (Bid Manager)

1. Begin each day on **Authority Desk**. **NON-CONFORMING** means that a mandatory gate is open, and the bid is lost with it,
   whatever its score. **Open mandatory gates** lists each one with its owner.
2. Go through the **Action Bucket**. It shows who owes what. When you have asked for something, select **Mark as asked for**.
   Only the Authority can waive an item.
3. Under **Search past bids** on **Operations**, find passages that answer a requirement. Select **Offer to the Authority**,
   and choose the requirement. Final Polish uses an offered passage first. This needs a shared folder: the hosted service cannot
   carry passages yet.
4. Under **Tools for this bid** on **Operations**, open **Layout rules of the tender** and select **Check the layout**. It lists
   the rules that the drafts break, and those that you have to check yourself.
5. Save the address for your own reminders on **Alerts and reminders**. The PC of the Authority sends them, and the list **What was
   sent** is on that PC.

[How readiness is counted](reference/readiness-model.md) explains the score. A bid is ready from 90%, or from the score that
the Authority set.

## Polish and release the bid (Authority)

1. Open **Final Polish**. Under **Ask for a suggestion**, choose a requirement and select **Draft a suggestion**. The AI runs on
   this PC and can take a few minutes. It drafts only from the files of your organisation.
2. For each suggestion, select **Show the suggestion** and read its source. Then type a reason, and select **Accept insertion**
   or **Reject insertion**. The lead reads the reason with the released bid. Nothing that the AI wrote enters the bid without
   this step.
3. Read each section draft once more. The app checks words, dates and names. It does not judge whether the bid is good.
4. Go to **Release the bid**. When something holds the release, the panel says what. Select **Approve & Release bid**.
5. Select **Save the bid pack…**. The saved copy is not encrypted. Keep it where only the bid team can open it.
6. Wait for the owners. Each one reads the release under **My section**, and selects **Accept the release** or **Send the
   release back…**. **Answers of the section owners** shows who has answered. A release that was sent back opens the bid again,
   and you release it once more.
7. Send the bid to the buyer the way the tender asks for. KotevIQ does not send it.

To learn whether Final Polish made the bid better, [let two people score it blind](runbooks/score-a-bid-blind.md).

## Close the tender (Authority)

1. When the buyer has decided, open **Operations** and go to **Outcomes of tenders**.
2. Choose the outcome, write what you learned, and enter the usual hours and the hours that you spent.
3. Select **Record outcome**, and read the question that follows. It says for how long the tender is kept, and how it is deleted
   after that. You cannot change the outcome, and nobody can reopen the tender. Save what you need before it is deleted.

## If something goes wrong

| What you see | What to do |
|---|---|
| The header says **Stale**, or that this PC is offline | Go on working. Sync when the connection is back. |
| **Changes that wait on this PC** stays above zero after a sync | The others do not have your work yet. Sync again, and tell your IT team when the number stays. |
| A red line at the top names the sync or the clock | [Respond to a sync alert or a clock alert](runbooks/respond-to-a-sync-or-clock-alert.md) |
| A colleague cannot open a tender | On the Authority's PC, use **Give a new PC the keys of this tender**. |
| A reminder was escalated | [Respond to an escalated reminder](runbooks/respond-to-an-escalated-reminder.md) |
| A PC is lost, or somebody leaves | [Respond on the same day](runbooks/lost-or-departed-laptop.md) |
