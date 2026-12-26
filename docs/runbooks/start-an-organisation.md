# How to start an organisation

Use this guide once, on the first PC that runs KotevIQ in your organisation. At the end that PC is the
Authority, the recovery kit is on paper with three people, and the team can join.

The person who approves each bid does this, because their key becomes the Authority: the only key that
adds people and releases a bid (C-10).
[ADR-0060](../adr/ADR-0060-the-first-authority-starts-the-organisation-in-the-app-and-the-work-pack-folder-is-chosen-in-the-window.md)
explains the order of the steps.

**Status.** Every step has a screen and is tested end to end through the app's own functions
(`uc_13_a_pc_with_nothing_on_it_becomes_the_authoritys_and_shares_a_tender_with_a_second_person`). It has not been run by a real
customer.

## Before you start

You need:

- the Authority's PC, with OS disk encryption on and KotevIQ installed;
- a printer, or a pen and three sheets of paper;
- three people who will each keep one recovery sheet, none of them in the same place as the PC;
- a folder that every team PC can reach and write to, such as a network drive or a synced folder.

## Make the recovery kit

1. On the Authority's PC, open KotevIQ. On **Set up this PC**, select **Set up KotevIQ for my
   organisation**.
2. Type the Authority's name and select **Make the recovery kit**.
3. Select **Print the three sheets**, or copy each one by hand. Any two sheets bring the tenders back
   if this PC is lost, so nobody may hold two.
4. Select **I have the three sheets**. Type two of them from the paper, and select **Start the
   organisation**. KotevIQ never shows the sheets again.
5. Give each sheet to its holder.

If KotevIQ is closed before the last step, the printed sheets are worthless. Destroy them and make a
new kit.

## Choose where Work Packs are kept

1. On the home screen, under **Where Work Packs are kept**, select **Choose the shared folder**, and
   choose the folder the team shares.
2. Do the same on every other PC when it joins.

If your IT team runs the hosted service instead, they set it up on each PC, and this panel says so.

## Add the team

1. Select **Add or manage people**.
2. Add the Bid Manager and each department lead as [how to enrol a PC](enrol-a-pc.md) describes. Do this
   before the first tender: each section of a tender goes to someone who is already listed.

## Start the first tender

1. Under **Start a new tender**, type the title.
2. Under **Who owns each section**, choose a person for each of the five sections. On the first tender
   every section starts with you. One person can own several
   ([ADR-0062](../adr/ADR-0062-a-person-chooses-who-owns-each-section-and-a-section-moves-with-its-work.md)).
3. Select **Start this tender**. KotevIQ opens the tender's Operations screen, where you can change the
   owners later.
4. Load the tender's documents there and confirm the deadline.
5. Select **Sync Work Pack**. Each colleague sees the tender after their own next sync.

## Check that it worked

- **Where Work Packs are kept** shows **Shared folder** on every PC, with the same folder name.
- **People and their PCs** lists every colleague as active, by name.
- A colleague's PC opens the tender after a sync.
