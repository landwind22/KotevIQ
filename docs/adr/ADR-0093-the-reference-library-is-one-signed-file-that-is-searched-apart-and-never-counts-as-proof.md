---
status: accepted
date: 2026-12-30
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# The Reference Library is one signed file that is searched apart and never counts as proof

## Context and Problem Statement

FR-94 promises a signed library of public standards and laws, and FR-93 a check of the layout rules that a tender and the
library ask for. The library that existed kept the names of its sources and threw their texts away, so no search could
find anything in it. Nothing could make a library file. Only the Authority could install one, and the people who search
are the leads and the Bid Manager. The layout check compared a rule with the words of the drafts only by its name, called
every rule "broken" that it could not compare, and answered in English in a French window.

## Considered Options

- One signed file with the texts, searched apart from the organisation's own documents.
- The texts as one more folder in the index of past bids.
- A library on a server that the app asks.

## Decision Outcome

Chosen option: one signed file, searched apart.

1. **One file holds the whole library.** The vendor signs the texts, and for each source its name, licence and rights, and
   the country and day of effect when it has them. The app checks the signature before it reads a word, and refuses a
   source without a licence or without its rights. A library replaces the one before as a whole, and an older one is
   refused.
2. **Each person installs it on their own PC**, under **This PC**, which every role has. It changes nothing for anybody
   else, and nothing of it is synced. The app notes the installation in its audit log. This replaces the rule of
   [ADR-0073](ADR-0073-every-open-item-is-due-on-the-submission-deadline.md) that the Authority alone decides on the
   library.
3. **A search shows the passages of the library in a list of their own**, below those of the organisation. Each is marked
   "External" and names its source, country, day of effect, licence and rights (FR-60). There is no button to attach,
   offer or rate one. A law proves nothing about a company, and a lead who is in a hurry must not mistake one for the
   other. For the same reason no suggestion is drafted from the library.
4. **The search in the library goes by words** and needs no model, so it works on every PC. The question and the answer
   stay on the PC.
5. **The layout check calls a rule broken only when the text of the drafts settles it.** Two kinds can be settled: a limit
   on the pages of the whole bid, and a form that no draft names, once there is a draft and the app can read all of them.
   The app reads such a rule only where it knows every word of the sentence: "The bid shall not exceed 40 pages", and near
   it. With "excluding annexes", "if", or "the successful bidder", the rule is listed for a person to check. So are a limit
   for one part, the names of files, the order, and a form whose name the app cannot tell. Each rule stands with its own
   words and the page or the source where they are. The app reads it with the lines beside it, also those on the next page,
   and with a line above it such as "If the bidder is a joint venture:". A rule that an addendum replaced or withdrew is left out, although the
   page still has it.
6. **The check says what it could not see:** drafts that are Word or PDF files or have not arrived, files of the tender
   that another PC read, pages without text, and rules beyond the 200 that the list holds.
7. **Rules of another country are left out**, and the check names those countries. A source without a country counts
   everywhere. A tender that names no country gets those sources alone.

The index of past bids was rejected, because one filter that is forgotten would turn a public text into proof. A server was
rejected, because the words of a search tell what a company is bidding for.

## Consequences

- Good, because `fr_94_a_search_shows_public_rules_beside_our_own_documents_and_never_among_them` fails when a passage of
  the library gets into the list of the organisation's own documents.
- Good, because `fr_93_the_layout_check_calls_broken_what_the_drafts_settle_and_lists_the_rest` has a rule of each kind.
- Good, because `fr_93_any_other_page_limit_is_left_to_a_person` has 23 sentences that look like a limit of the bid and
  are none, or not surely one. A false "broken" costs a team hours before a deadline.
- Bad, because the file still goes to each PC by hand. Signed update notices (`reference-library-latest.json` on the
  updater origin, a bundled `reference-library.notice.json`, or a shared `reference-library-notice.json`) tell each PC
  when a newer verified library exists without sending tender or organisation metadata.
- Bad, because the rules are found by English words, like the requirements of a tender. A French law gives none.
- Bad, because the number of pages is an estimate from the number of characters.
- Bad, because the country is compared as a word. A library that says "Nigeria" does not match a tender that says "NG".
