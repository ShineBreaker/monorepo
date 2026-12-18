package gui

// AppSource must implement the whole Actions interface: the shell type-asserts
// the source to Actions at runtime, so a method added to the interface but not
// to AppSource silently kills every write path. This compile-time assertion
// fails the build instead.
var _ Actions = AppSource{}
