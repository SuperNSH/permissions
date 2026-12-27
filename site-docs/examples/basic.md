---
title: Basic permission screen
summary: A screen that shows camera status, requests it and opens settings.
---

## Complete screen

```tsx
import { mount, signal, Text, View } from "nsh";
import { Permissions, PermissionsError } from "nsh-permissions";

const permissions = new Permissions();
const message = signal("checking");

function show(work: Promise<string>) {
  work.then(
    (status) => message.set(status),
    (error: unknown) => message.set(error instanceof PermissionsError ? error.code : "unknown error"),
  );
}

function App() {
  show(permissions.check("camera"));

  return (
    <View class="flex-1 gap-3 p-4">
      <Text>{message()}</Text>
      <Text role="button" onPress={() => show(permissions.request("camera"))}>Request camera</Text>
      <Text role="button" onPress={() => show(permissions.openSettings("camera").then(() => "opened settings"))}>
        Open settings
      </Text>
    </View>
  );
}

mount(App);
```

A fuller app is in [examples/demo](https://github.com/SuperNSH/permissions/blob/master/examples/demo/App.tsx), and a Rust screen with a headless test is in [examples/rust-app](https://github.com/SuperNSH/permissions/blob/master/examples/rust-app/src/lib.rs).
