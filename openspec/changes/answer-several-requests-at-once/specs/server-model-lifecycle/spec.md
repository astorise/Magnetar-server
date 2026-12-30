## ADDED Requirements

### Requirement: Several Requests Of One Checkpoint
`Magnetar-server` SHALL advance together at most as many requests of one checkpoint as the operator allows, four when none is named, and SHALL take in a waiting request without waiting for the running ones to end. What a request is answered SHALL NOT depend on the others.

#### Scenario: A request arrives during a long answer
- **WHEN** the operator allows two requests at once and a second one arrives while the first is being answered
- **THEN** the second one's answer starts before the first one's ends
- **AND** each gets the answer it gets alone

#### Scenario: One request at a time when the operator asks for it
- **WHEN** the operator allows one request at once and several arrive
- **THEN** each answer ends before the next one starts

#### Scenario: Several requests by default
- **WHEN** the operator names no limit and several requests arrive
- **THEN** up to four of them advance together

#### Scenario: No room for one more history
- **WHEN** the device refuses the memory of a request while others are being answered
- **THEN** that request waits until one of them ends, and is then answered as if alone

#### Scenario: A streamed request goes first
- **WHEN** a request that streams and one that does not both wait for a place
- **THEN** the one that streams takes the next place, unless the other has waited long enough

#### Scenario: A client leaves before its turn
- **WHEN** the client of a waiting request leaves
- **THEN** the server SHALL NOT compute an answer for it
