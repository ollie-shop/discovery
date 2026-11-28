# The discovery loop

```mermaid
flowchart LR
  A[Context check<br/>what exists, rules] --> B[Measurement ruler<br/>num/den/unit/window + traps]
  B -->|checks fail| X[Measurement items<br/>verdicts blocked]
  B --> C[Gap → N missing<br/>conversions/month]
  C --> D[Bugs first<br/>measured loss]
  D --> E[Segment contributions<br/>device → visitor → browser → step → free levels]
  E --> F[Mechanism<br/>data + synthetic shoppers + replays]
  F --> G[Sized, falsifiable hypotheses]
  G --> H[Independent critic]
  H --> I[Prototype / draft preview]
  I --> J[One recommendation<br/>+ backlog]
  J --> K[Test / ship & monitor]
  K -->|human review marks, outcomes| A
```
