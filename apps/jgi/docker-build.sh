#!/bin/bash

set -e

# Verify that all the required environment variables are set
declare -A REQUIRED_VARIABLES
REQUIRED_VARIABLES["JIOPAD_VERSION"]="${JIOPAD_VERSION}"
REQUIRED_VARIABLES["API_ADDRESS"]="${API_ADDRESS}"
REQUIRED_VARIABLES["API_PORT"]="${API_PORT}"
REQUIRED_VARIABLES["EXPLORER_ADDRESS"]="${EXPLORER_ADDRESS}"
REQUIRED_VARIABLES["JIO_LIVE_ADDRESS"]="${JIO_LIVE_ADDRESS}"

REQUIRED_VARIABLE_NOT_SET=false
for REQUIRED_VARIABLE_NAME in "${!REQUIRED_VARIABLES[@]}"; do
  if [ -z "${REQUIRED_VARIABLES[$REQUIRED_VARIABLE_NAME]}" ]; then
    echo "${REQUIRED_VARIABLE_NAME} is not set";
    REQUIRED_VARIABLE_NOT_SET=true
    fi
done

if [ true = "${REQUIRED_VARIABLE_NOT_SET}" ]; then
  echo
  echo "The following environment variables are required:"
  for REQUIRED_VARIABLE_NAME in "${!REQUIRED_VARIABLES[@]}"; do
    echo "${REQUIRED_VARIABLE_NAME}"
  done
  exit 1
fi

# Build processing
docker build -f processing/Dockerfile --network=host -t jio-graph-inspector-processing:latest --build-arg JIOPAD_VERSION="${JIOPAD_VERSION}" --build-arg JIOPAD_REPOSITORY="${JIOPAD_REPOSITORY}" processing

# Build api
docker build -f api/Dockerfile --network=host -t jio-graph-inspector-api:latest api

# Build web
REACT_APP_API_ADDRESS="${API_ADDRESS}:${API_PORT}"
REACT_APP_EXPLORER_ADDRESS="${EXPLORER_ADDRESS}"
REACT_APP_JIO_LIVE_ADDRESS="${JIO_LIVE_ADDRESS}"
docker build -f web/Dockerfile --network=host --build-arg REACT_APP_API_ADDRESS="${REACT_APP_API_ADDRESS}" --build-arg REACT_APP_JIO_LIVE_ADDRESS="${REACT_APP_JIO_LIVE_ADDRESS}" --build-arg REACT_APP_EXPLORER_ADDRESS=${REACT_APP_EXPLORER_ADDRESS} -t jio-graph-inspector-web:latest web
