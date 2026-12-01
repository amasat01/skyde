// A plugin whose view throws when it is mounted: the host must show its error card and go on.
export function start() {
  return {
    files: { boom: { parse: (text) => text, serialise: (value) => value } },
    views: {
      main: {
        mount() {
          throw new Error("boom: mount failed");
        },
      },
    },
  };
}
