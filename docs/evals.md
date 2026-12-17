# Evals: grading MailCraft's AI assistant

The evals ask the assistant questions from a question set and grade each run. They use only the
sample mailbox (`mailcraft_engine::sample`), made up for MailCraft, in a folder of their own:
never real mail, and never an account's settings or keys. The harness is
`apps/mailcraft-cli/src/evals.rs`.

## In the test suite

```text
cargo test -p mailcraft-cli evals
```

Each question's model is scripted: its set gives the answers, in order, and the engine's own
tools run them (`$first` in a tool's input is the first message the chat's last search found,
`$found` all of them). The run checks that the tools find what the question needs and that its
changes are proposed. Nothing goes to a model.

## With a real model

Run only by hand, by naming the model:

```text
MAILCRAFT_EVAL_MODEL="http://localhost:11434 gemma4:12b" \
  cargo test -p mailcraft-cli --release evals::tests::real -- --ignored --nocapture
```

- `MAILCRAFT_EVAL_MODEL`: `<address> <model> [api]`; the API is `ollama` unless `openAi` or
  `anthropic` is named. A model elsewhere than this computer or its network is refused unless
  `MAILCRAFT_EVAL_CLOUD=1` is set too, with its key in `MAILCRAFT_EVAL_KEY`.
- `MAILCRAFT_EVAL_JUDGE`: a model, named the same way, that grades each answer against its
  question's rubric (`judge`), answering PASS or FAIL. Optional: without it, only the checks
  grade.
- `MAILCRAFT_EVAL_ONLY`: question ids, separated by commas, to run those alone.
- `MAILCRAFT_EVAL_SET`: a question set file to run instead of the bundled ones.
- `MAILCRAFT_EVAL_OUT`: a file to keep the results in, as JSON.
- `MAILCRAFT_EVAL_BASELINE`: a file kept earlier with `MAILCRAFT_EVAL_OUT`. The run says which
  questions passed then and fail now, and which are fixed. Use it to compare a change of prompt,
  skill or model.

A line is printed for each question: whether it passed, which checks failed, how many questions
went to the model, the tools it called and the tokens its server counted. The totals follow.
Nothing is approved: a change proposed ends the question.

## Question sets

The bundled sets are in `apps/mailcraft-cli/evals/`, one JSON file each:

```json
{
  "name": "assistant",
  "questions": [
    {
      "id": "poster-order-number",
      "ask": "What is the order number of the festival poster proof?",
      "checks": { "called": ["find_messages", "read_message"], "found": [["4471"]], "says": [["4471"]] },
      "judge": "The answer gives the order number 4471.",
      "scripted": [
        { "calls": [{ "name": "find_messages", "input": { "query": "festival poster proof" } }] },
        { "calls": [{ "name": "read_message", "input": { "id": "$first" } }] },
        { "text": "The festival poster proof's order number is 4471." }
      ]
    }
  ]
}
```

The checks, all matched without regard to case:

| Check | Passes when |
|---|---|
| `called` | each tool named was called |
| `notCalled` | none of the tools named was called |
| `found` | for each group, what the tools gave back has one of its words |
| `says` | for each group, the answer has one of its words |
| `notSays` | the answer has none of the words |
| `proposes` | a change by `tool` was proposed, its card saying `says` |
| `maxSteps` | the model called tools in at most that many answers |

A check the harness doesn't know is an error, so a misspelled check can't pass unchecked. A
run that ends with an error fails.
