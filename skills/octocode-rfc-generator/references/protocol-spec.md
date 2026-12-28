# Protocol and publication checks

Choose the destination first. A project RFC records a decision for its owner. An IETF submission starts as an Internet-Draft and follows the target stream’s review and publication process. Use the requested venue’s template for that deliverable. Run the Octocode report checker only on documents using the Octocode format. [IETF process](https://www.ietf.org/process/rfcs/)

| When | What the reader needs |
|---|---|
| Project proposal | Explain the motivating use case, design, drawbacks, alternatives (including doing nothing), relevant prior art and unresolved questions. Reuse the same example to explain the implementation. [Rust RFC template](https://github.com/rust-lang/rfcs/blob/master/0000-template.md) |
| Changing a protocol | Identify participants and the contract each implements. Give a concrete exchange, encoding and field semantics, valid transitions, error handling and compatibility across versions. Include a conformance example for success and for a material failure. |
| Using normative keywords | If adopting BCP 14, use its declaration and cite both RFCs. Reserve uppercase keywords for requirements with that defined meaning. [RFC 2119](https://www.rfc-editor.org/rfc/rfc2119) and [RFC 8174](https://www.rfc-editor.org/rfc/rfc8174) |
| Preparing an IETF submission | Check current author guidance for the stream, abstract, Status of This Memo, copyright notice, introduction, Security Considerations, IANA Considerations, normative and informative references, and authors’ addresses. Document registry actions or state that none are needed. Validate the draft with the venue’s tools before claiming submission readiness. [Author resources](https://authors.ietf.org/en/required-content) and [RFC Style Guide](https://www.rfc-editor.org/rfc/rfc7322) |
